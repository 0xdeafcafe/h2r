//! A reference is one well. Its name opens the picker and its inset
//! arrow follows the target. Clear, Copy name and Import live in the
//! row menu (docs/apps/studio/tag-fields.md, "Choices, switches and references").
//! A reserved zero is shown only. A missing target has no arrow and
//! its menu copies the stored kind and id instead of the name.
//!
//! [`buttons`] gives the availability of the four actions for both the
//! window and `tag.reference`. Both use [`clear_action`] to clear the
//! datum in one undo step without changing the kind word.
use map::{FourCC, TagId};
use serde_json::{Value, json};
use tags::registry::Kind;
use tags::repo::TagKey;

use super::{Cx, Row, picker, reference_jump, row};
use crate::app::tag_bundle::ImportOptions;
use crate::app::{Action, TagAction, TagDoc, TagWrite, tag_api};
use crate::theme;
use crate::ui::tags::preview;

/// Why Open, Import and Clear are off on a reference to no tag.
pub const NO_TAG: &str = "The reference names no tag.";
/// Why Open and Import are off on a reference to a tag the map lacks.
pub const MISSING: &str = "The tag it names is not in this scenario.";
/// Why Import is off where no file dialog can open.
pub const NO_DIALOG: &str = "Import a bundle over the tag from the Tags tool, or with tag.import.";

/// Why every action is off on a reserved zero: the format keeps a zero
/// word there, which names no tag (finding 14).
pub const RESERVED_ZERO: &str = "Unused (0): the format keeps a zero here, never a tag. Shown only.";

/// What a reference's datum names (docs/apps/studio/tag-fields.md,
/// "Choices, switches and references"): a tag the map has; no tag (`None`, the format's empty
/// value `0xffffffff`); a reserved zero (`Unused (0)`, read-only, no
/// Clear); or a tag the map lacks (`Missing`, a red well with its group
/// and id, **Copy** and **Pick**).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Set,
    None,
    Unused,
    Missing,
}

impl State {
    /// The state of a reference to datum `id`.
    pub fn of(doc: &TagDoc, id: u32) -> Self {
        if id == u32::MAX {
            State::None
        } else if id == tags::defs::ZERO_DATUM.0 {
            State::Unused
        } else if doc.tag(TagId(id)).is_some() {
            State::Set
        } else {
            State::Missing
        }
    }

    /// The word `tag.reference` answers with.
    pub fn id(self) -> &'static str {
        match self {
            State::Set => "set",
            State::None => "none",
            State::Unused => "unused",
            State::Missing => "missing",
        }
    }
}

/// Why each reference action is off. The API calls these `buttons`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons {
    /// **Choose tag...** opens the pick dialog.
    pub pick: Option<&'static str>,
    pub open: Option<&'static str>,
    pub import: Option<&'static str>,
    pub clear: Option<&'static str>,
}

/// The actions of a reference to datum `id` (`u32::MAX` for no tag) on a
/// row that is `read_only` for that reason. Open works on a read-only
/// tag; Import needs the referenced tag itself to be one the map writes. A
/// reserved zero has none ([`RESERVED_ZERO`]); a missing tag keeps Pick
/// and Clear.
pub fn buttons(doc: &TagDoc, read_only: Option<&'static str>, id: u32) -> Buttons {
    if State::of(doc, id) == State::Unused {
        let why = Some(read_only.unwrap_or(RESERVED_ZERO));
        return Buttons { pick: why, open: why, import: why, clear: why };
    }
    let target = if id == u32::MAX {
        Err(NO_TAG)
    } else {
        doc.tag(TagId(id)).map(|t| t.id).ok_or(MISSING)
    };
    Buttons {
        pick: read_only,
        open: target.err(),
        import: match target {
            Ok(tag) => doc.refusal(tag),
            Err(why) => Some(why),
        },
        clear: read_only.or((id == u32::MAX).then_some(NO_TAG)),
    }
}

/// The lines a reference row adds under the hover card's identity: the kinds
/// the field takes, and why it cannot be changed.
fn card_note(takes: Option<&str>, refused: Option<&str>) -> String {
    takes.into_iter().chain(refused).collect::<Vec<_>>().join("\n")
}

/// The datum a reference field's bytes name: a tag reference's second
/// word, a datum's only one.
pub fn datum(kind: &Kind, bytes: &[u8]) -> Option<u32> {
    let at = match kind {
        Kind::TagRef { .. } => 4,
        Kind::Datum { .. } => 0,
        _ => return None,
    };
    let b = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The write that clears the reference field at `address`: no tag in its
/// datum, the kind word of a tag reference left as it is.
pub fn cleared(kind: &Kind, address: u32) -> Option<(u32, Vec<u8>)> {
    let none = u32::MAX.to_le_bytes().to_vec();
    match kind {
        Kind::TagRef { .. } => Some((address + 4, none)),
        Kind::Datum { .. } => Some((address, none)),
        _ => None,
    }
}

/// The command that clears the reference at `path` to the format's empty
/// value: none when it names no tag already; an error for a reserved zero
/// (it stays zero), a field that is not a reference or a tag that is not
/// written.
pub fn clear_action(doc: &TagDoc, tag: TagId, path: &str) -> Result<Option<TagAction>, String> {
    if let Some(why) = doc.refusal(tag) {
        return Err(why.into());
    }
    let (at, _, f) = tag_api::resolve(doc, tag, path)?;
    let address = at + f.offset;
    let (to, bytes) =
        cleared(&f.kind, address).ok_or_else(|| format!("{} is not a tag reference", f.name))?;
    let now = doc
        .read(tag, address, f.kind.width())
        .ok_or("the field is outside the tag's address space")?;
    match datum(&f.kind, &now) {
        Some(u32::MAX) => return Ok(None),
        Some(0) => return Err(RESERVED_ZERO.into()),
        _ => {}
    }
    Ok(Some(TagAction::Write(TagWrite {
        tag,
        address: to,
        bytes,
        label: format!("Clear {}", f.name),
        merge: None,
    })))
}

/// The reference row at `path` as `tag.reference` answers it: the tag it
/// names, the row's text, the kinds it takes and why each action is off.
pub fn row_json(doc: &TagDoc, tag: TagId, path: &str) -> Result<Value, String> {
    let (at, _, f) = tag_api::resolve(doc, tag, path)?;
    let groups: &[FourCC] = match &f.kind {
        Kind::TagRef { groups } | Kind::Datum { groups } => groups,
        _ => return Err(format!("{} is not a tag reference", f.name)),
    };
    let address = at + f.offset;
    let now = doc
        .read(tag, address, f.kind.width())
        .ok_or("the field is outside the tag's address space")?;
    let id = datum(&f.kind, &now).unwrap_or(u32::MAX);
    let read_only = row::reason(&f.kind, false, doc.refusal(tag));
    let b = buttons(doc, read_only, id);
    let target = doc.tag(TagId(id)).map(|t| {
        json!({
            "id": format!("{:#010x}", t.id.0),
            "group": tags::defs::fourcc_text(t.group),
            "name": t.name,
        })
    });
    let kinds: Vec<Value> = picker::kinds(doc, groups)
        .into_iter()
        .map(|g| json!({ "group": tags::defs::fourcc_text(g), "name": row::kind_words(doc, g) }))
        .collect();
    Ok(json!({
        "target": target,
        "missing": State::of(doc, id) == State::Missing,
        "state": State::of(doc, id).id(),
        "text": row::reference_text(doc, id),
        "kinds": kinds,
        "buttons": { "pick": b.pick, "open": b.open, "import": b.import, "clear": b.clear },
    }))
}

/// The file a bundle is imported from: the Tags tool's own dialog.
fn import_file(dialogs: bool) -> Option<std::path::PathBuf> {
    crate::ui::tags::import_dialog(dialogs)
}

/// A missing reference still has an identity to copy even when the map
/// has no target to open. Only a TagRef carries a group word.
fn missing_id(id: u32, word: Option<FourCC>) -> String {
    match word {
        Some(g) => format!("{}:{id:#010x}", tags::defs::fourcc_text(g)),
        None => format!("{id:#010x}"),
    }
}

/// The name on the left and the quieter type or picking hint at the right.
/// The picker and the API keep the full path.
fn well_text(doc: &TagDoc, id: u32, word: Option<FourCC>) -> (String, String) {
    match State::of(doc, id) {
        State::None => ("None".into(), "Choose…".into()),
        State::Unused => ("Unused (0)".into(), String::new()),
        State::Missing => (format!("Missing {}", missing_id(id, word)), String::new()),
        State::Set => {
            let tag = doc.tag(TagId(id)).expect("a set reference has a target");
            (tag_api::display_name(doc, tag.id), row::kind_name(doc, tag.group))
        }
    }
}

/// Allow both words and their insets. A set value also carries a glyph
/// and an Open square. Very long names still elide in a normal column.
pub(super) fn minimum(ui: &dear_imgui_rs::Ui, doc: &TagDoc, kind: &Kind, bytes: &[u8]) -> f32 {
    let id = datum(kind, bytes).unwrap_or(u32::MAX);
    let word = matches!(kind, Kind::TagRef { .. }).then(|| FourCC::from_u32(super::le(bytes, 0, 4) as u32));
    let (name, note) = well_text(doc, id, word);
    let mut width = 16.0 + ui.calc_text_size(&name)[0];
    if !note.is_empty() {
        width += 8.0 + ui.calc_text_size(&note)[0];
    }
    if State::of(doc, id) == State::Set {
        width += 22.0 + theme::control_h();
    }
    width.ceil().clamp(super::sheet::S, super::sheet::VALUE)
}

/// One lined well. Its picker stops at the inset arrow so their mouse and
/// keyboard targets never overlap. A narrow well shortens both words.
fn pick_well(
    ui: &dear_imgui_rs::Ui,
    width: f32,
    state: State,
    name: &str,
    note: &str,
    group: Option<FourCC>,
) -> bool {
    let h = theme::control_h();
    let pick_w = if group.is_some() { (width - h).max(1.0) } else { width };
    let (pick, hover, held) = theme::press_box(ui, &format!("{name}###ref-pick"), [pick_w, h]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    let (fill, edge) = theme::form_well(hover || held);
    let line = if state == State::Missing { theme::ERROR } else { edge };
    dl.add_rect([x, y], [x + width, y + h], fill).rounding(theme::FORM_R).filled(true).build();
    dl.add_rect([x + 0.5, y + 0.5], [x + width - 0.5, y + h - 0.5], line)
        .rounding(theme::FORM_R)
        .build();
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    let mut left = x + 8.0;
    let right = x + pick_w - 8.0;
    if let Some(group) = group && right - left >= 70.0 {
        let (glyph, ink) = theme::type_glyph::tag(group);
        dl.add_text([left, ty], ink, glyph);
        left += 22.0;
    }
    let mut room = right - left;
    if !note.is_empty() && room >= 48.0 {
        // A short name leaves more than half the well for the type.
        let available = room - 8.0;
        let name_w = ui.calc_text_size(name)[0].min(available * 0.5);
        let note = theme::fit(ui, note, available - name_w);
        let width = ui.calc_text_size(&note)[0];
        dl.add_text([right - width, ty], theme::FAINT, note);
        room -= width + 8.0;
    }
    let ink = match state {
        State::None | State::Unused => theme::DIM,
        State::Missing | State::Set => theme::TEXT,
    };
    let shown = if room >= ui.calc_text_size(theme::ELLIPSIS)[0] {
        theme::fit(ui, name, room)
    } else {
        String::new()
    };
    if shown != name {
        crate::probe::shown_last_item(&shown);
    }
    dl.add_text([left, ty], ink, shown);
    theme::nav_ring(ui);
    pick
}

/// The arrow has the well's last square to itself. It remains enabled on
/// a read-only reference, even though its picker is disabled.
fn open_arrow(ui: &dear_imgui_rs::Ui) -> bool {
    let h = theme::control_h();
    ui.same_line_with_spacing(0.0, 0.0);
    let (open, hover, held) = theme::press_box(ui, "↗##ref-open", [h, h]);
    let [x, y] = ui.item_rect_min();
    let dx = ((h - ui.calc_text_size("↗")[0]) * 0.5).round();
    let dy = ((h - ui.text_line_height()) * 0.5).round();
    let ink = theme::eased_ink(theme::DIM, theme::TEXT, hover, held);
    theme::paint().add_text([x + dx, y + dy], ink, "↗");
    theme::nav_ring(ui);
    ui.set_item_tooltip("Open the tag · Cmd-click or middle-click opens a new tab");
    open
}

impl Cx<'_, '_> {
    /// Pick on the name and follow on the arrow. A missing target has an
    /// error line and a note beneath the well, a reserved zero is read-only.
    pub(super) fn reference(
        &mut self,
        r: &Row,
        groups: &[FourCC],
        id: u32,
        word: Option<FourCC>,
    ) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let doc = self.doc;
        let state = State::of(doc, id);
        let target = doc.tag(TagId(id)).filter(|_| state == State::Set);
        let (name, note) = well_text(doc, id, word);
        let b = buttons(doc, r.read_only, id);
        let room = self.value_width(r);
        {
            let reason = match state {
                State::Unused => Some("Reserved zero, shown only"),
                _ => b.pick.map(|why| why.trim_end_matches('.')),
            };
            let _off = theme::off(ui, reason);
            let note = if state == State::None && reason.is_some() { "" } else { &note };
            if pick_well(ui, room, state, &name, note, target.map(|t| t.group)) {
                self.open_picker(r, picker::What::Reference);
            }
        }
        if state == State::Unused {
            return None;
        }
        let takes = (!groups.is_empty()).then(|| {
            let kinds: Vec<String> = groups.iter().map(|g| row::kind_name(doc, *g)).collect();
            format!("Field takes {}", kinds.join(", "))
        });
        if let Some(t) = target {
            // The shared card says which tag this is and shows it.
            let note = card_note(takes.as_deref(), b.pick);
            preview::offer(ui, &TagKey::new(t.group, &t.name), &note);
        } else if b.pick.is_none() && ui.is_item_hovered() {
            let tip = takes.map_or_else(|| "Choose a tag".to_owned(), |kinds| format!("Choose a tag · {kinds}"));
            ui.set_item_tooltip(tip);
        }
        // A tag dragged from the Browser sets the reference, when the
        // field takes its kind.
        let tag = self.tag;
        self.actions.extend(crate::ui::interact::drop_target(
            ui,
            |p| {
                matches!(p, crate::app::interact::Payload::Tag(_)).then(|| {
                    crate::app::interact::Target::Field {
                        tag,
                        path: r.path.clone(),
                    }
                })
            },
            |p, t| crate::app::interact::doc_drop_check(doc, p, t),
        ));
        if let Some(target) = target {
            let open = open_arrow(ui);
            let middle = ui.is_item_clicked_with_button(dear_imgui_rs::MouseButton::Middle);
            if open || middle {
                let io = ui.io();
                if middle || io.key_ctrl() || io.key_super() {
                    self.actions.push(Action::OpenTagBeside(target.id));
                } else {
                    let jump = reference_jump(doc, self.trail, &self.prefix, &r.field.name, target.id, self.st.browsing);
                    self.actions.push(jump);
                }
            }
        }
        (state == State::Missing).then(|| (MISSING.to_owned(), theme::ERROR))
    }

    /// The reference's commands share the row menu and its hit target.
    pub(super) fn reference_menu(&mut self, r: &Row) {
        let ui = self.ui;
        let Some(bytes) = self.doc.read(self.tag, r.address, r.field.kind.width()) else { return };
        let Some(id) = datum(&r.field.kind, &bytes) else { return };
        if id == 0 || id == u32::MAX {
            return;
        }
        let doc = self.doc;
        let target = doc.tag(TagId(id));
        let full = target.map(|t| format!("{}:{}", tags::defs::fourcc_text(t.group), t.name));
        let mut b = buttons(self.doc, r.read_only, id);
        if b.import.is_none() && !self.st.dialogs {
            b.import = Some(NO_DIALOG);
        }
        if menu_row(ui, "Choose tag...##ref-choose", b.pick, "Pick another tag by name, path or kind") {
            self.open_picker(r, picker::What::Reference);
        }
        if menu_row(ui, "Open in new tab##ref-beside", b.open, "Open the referenced tag in a tab beside this one")
            && let Some(target) = target
        {
            self.actions.push(Action::OpenTagBeside(target.id));
        }
        if let Some(full) = &full
            && menu_row(ui, "Copy name##ref-copy-name", None, "Copy the tag's group and path")
        {
            crate::ui::interact::set_system_text(ui, full);
        }
        if target.is_none() && menu_row(ui, "Copy missing id##ref-copy", None, "Copy the missing tag's kind and id") {
            let word = matches!(r.field.kind, Kind::TagRef { .. })
                .then(|| FourCC::from_u32(super::le(&bytes, 0, 4) as u32));
            crate::ui::interact::set_system_text(ui, &missing_id(id, word));
        }
        let clear = clear_action(doc, self.tag, &r.path);
        let why = b.clear.or_else(|| clear.as_ref().err().map(String::as_str));
        if menu_row(ui, "Clear###ref-clear", why, "Set the reference to no tag")
            && let Ok(Some(action)) = clear
        {
            self.actions.push(Action::Tag(action));
            self.actions.push(Action::Tag(TagAction::Seal));
        }
        ui.separator();
        if menu_row(
            ui,
            "Import...##ref-import",
            b.import,
            "Replace this tag from a bundle in one undo step",
        ) && let Some(target) = target.map(|t| t.id)
            && let Some(path) = import_file(self.st.dialogs)
        {
            self.actions.push(Action::TagImport {
                path,
                options: ImportOptions {
                    target: Some(target),
                    skip_missing: false,
                },
            });
        }
        ui.separator();
    }
}

/// One row of the reference menu: off with `why` on hover when it cannot
/// run. True when clicked.
fn menu_row(ui: &dear_imgui_rs::Ui, label: &str, why: Option<&str>, tip: &str) -> bool {
    let clicked = theme::MenuEntry::new(label).why(why.map(|s| s.trim_end_matches('.'))).show(ui);
    if why.is_none() && ui.is_item_hovered() {
        ui.set_item_tooltip(tip);
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_tests;

    #[test]
    fn the_card_note_says_the_kinds_and_the_refusal() {
        assert_eq!(card_note(Some("Field takes bitmap"), Some("Shown only.")), "Field takes bitmap\nShown only.");
        assert_eq!(card_note(None, None), "");
    }

    /// The set well pairs a short name with its type, the empty one offers
    /// the picker. The arrow and menu commands respect read-only and
    /// missing targets. Clear keeps the kind and takes one undo step.
    #[test]
    fn a_reference_well_names_the_tag_and_type_and_menu_clear_is_one_step() {
        let dir = std::env::temp_dir().join(format!("h2studio-reference-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let kit = scenario_edit::fixture::id(3);

        assert_eq!(well_text(&app.tags, kit.0, None), ("kit".into(), "Item collection".into()));
        let set = row_json(&app.tags, weap, "parts[0].item").unwrap();
        assert_eq!(set["target"]["name"], "objects\\test\\kit");
        assert_eq!(set["missing"], false);
        // The kit's group has no layout in the invented registry, so a
        // bundle cannot replace it: Import says so, and the rest are on.
        let no_layout = crate::app::tag_doc::NO_LAYOUT;
        assert_eq!(
            set["buttons"],
            json!({"pick": null, "open": null, "import": no_layout, "clear": null})
        );
        assert_eq!(
            buttons(&app.tags, None, kit.0),
            Buttons {
                import: Some(no_layout),
                ..Buttons::default()
            }
        );

        assert_eq!(well_text(&app.tags, u32::MAX, None), ("None".into(), "Choose…".into()));
        let none = row_json(&app.tags, weap, "parts[1].item").unwrap();
        assert_eq!(none["target"], Value::Null);
        assert_eq!(none["text"], "No tag");
        assert_eq!(
            none["buttons"],
            json!({"pick": null, "open": NO_TAG, "import": NO_TAG, "clear": NO_TAG})
        );
        assert_eq!(clear_action(&app.tags, weap, "parts[1].item"), Ok(None));
        assert!(
            clear_action(&app.tags, weap, "speed").is_err(),
            "not a reference"
        );

        // A row that is shown only: the dialog and Clear are off, Open is on.
        let shown_only = buttons(&app.tags, Some("Shown only."), kit.0);
        assert_eq!(shown_only.pick, Some("Shown only."));
        assert_eq!(shown_only.clear, Some("Shown only."));
        assert_eq!(shown_only.open, None);
        // A datum the map has no tag for.
        let missing = buttons(&app.tags, None, 0x1234_5678);
        assert_eq!(missing.pick, None, "a missing target can be replaced");
        assert_eq!(well_text(&app.tags, 0x1234_5678, None).0, "Missing 0x12345678");
        assert_eq!(
            well_text(&app.tags, 0x1234_5678, Some(FourCC(*b"itmc"))).0,
            "Missing itmc:0x12345678"
        );
        assert_eq!(
            (missing.open, missing.import, missing.clear),
            (Some(MISSING), Some(MISSING), None)
        );

        let clear = clear_action(&app.tags, weap, "parts[0].item")
            .unwrap()
            .unwrap();
        app.dispatch(Action::Tag(clear));
        let bytes = app.tags.read(weap, tag_tests::PARTS, 8).unwrap();
        assert_eq!(
            bytes[..4],
            FourCC(*b"itmc").as_u32().to_le_bytes(),
            "the kind is kept"
        );
        assert_eq!(bytes[4..], u32::MAX.to_le_bytes());
        assert_eq!(
            row_json(&app.tags, weap, "parts[0].item").unwrap()["target"],
            Value::Null
        );
        app.dispatch(Action::Undo);
        assert_eq!(
            app.tags.read(weap, tag_tests::PARTS + 4, 4).unwrap(),
            kit.0.to_le_bytes()
        );
        assert!(app.tags.patches().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The id a reference row draws is the datum its bytes hold, the one
    /// `tag.reference` answers with: a row with a target never draws as
    /// `None` (the `Model` row of a weapon did, drawn over by the row
    /// after it when a reference left the cursor on its own line).
    #[test]
    fn a_reference_rows_drawn_id_is_the_target_the_api_names() {
        let dir = std::env::temp_dir().join(format!("h2studio-reference-id-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let kit = scenario_edit::fixture::id(3);
        for (path, want) in [("parts[0].item", kit.0), ("parts[1].item", u32::MAX)] {
            let (at, _, f) = tag_api::resolve(&app.tags, weap, path).unwrap();
            let bytes = app.tags.read(weap, at + f.offset, f.kind.width()).unwrap();
            let id = datum(&f.kind, &bytes).unwrap_or(u32::MAX);
            assert_eq!(id, want, "{path}");
            let row = row_json(&app.tags, weap, path).unwrap();
            match row["target"]["id"].as_str() {
                Some(text) => assert_eq!(text, format!("{id:#010x}"), "{path}"),
                None => assert_eq!(id, u32::MAX, "{path}"),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// A reserved zero (finding 14): `Unused (0)`, shown only, with no
    /// Clear, and `tag.reference` says so; Clear on a set reference writes
    /// the format's empty value (`0xffffffff`) and keeps the kind word.
    #[test]
    fn a_reserved_zero_has_no_clear_and_clear_keeps_the_formats_empty_value() {
        let dir = std::env::temp_dir().join(format!("h2studio-reference-zero-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let second = tag_tests::PARTS + 0xc;
        app.dispatch(Action::Tag(TagAction::Write(TagWrite {
            tag: weap,
            address: second + 4,
            bytes: 0u32.to_le_bytes().to_vec(),
            label: "zero".into(),
            merge: None,
        })));
        assert_eq!(State::of(&app.tags, 0), State::Unused);
        assert_eq!(well_text(&app.tags, 0, None), ("Unused (0)".into(), String::new()));
        assert_eq!(State::of(&app.tags, u32::MAX), State::None);
        assert_eq!(State::of(&app.tags, 0x1234_5678), State::Missing);
        assert_eq!(State::of(&app.tags, scenario_edit::fixture::id(3).0), State::Set);

        let zero = row_json(&app.tags, weap, "parts[1].item").unwrap();
        assert_eq!(zero["state"], "unused");
        assert_eq!(zero["text"], "Unused (0)");
        assert_eq!(zero["missing"], false);
        assert_eq!(zero["buttons"]["clear"], RESERVED_ZERO);
        assert_eq!(zero["buttons"]["pick"], RESERVED_ZERO);
        assert_eq!(clear_action(&app.tags, weap, "parts[1].item"), Err(RESERVED_ZERO.to_owned()));
        let cx = row::Context { link: row::Link::Off, issues: crate::play::issues::IssueIndex::empty(), prefix: "" };
        let (at, child, _) = tag_api::resolve(&app.tags, weap, "parts[1].item").unwrap();
        let rows = row::rows(&app.tags, weap, at, &child, &cx);
        assert_eq!(rows[0].read_only, Some(RESERVED_ZERO), "shown only");

        let set = row_json(&app.tags, weap, "parts[0].item").unwrap();
        assert_eq!(set["state"], "set");
        let before = app.tags.read(weap, tag_tests::PARTS, 4).unwrap();
        app.dispatch(Action::Tag(clear_action(&app.tags, weap, "parts[0].item").unwrap().unwrap()));
        let after = app.tags.read(weap, tag_tests::PARTS, 8).unwrap();
        assert_eq!(after[..4], before[..], "the kind word is kept");
        assert_eq!(after[4..], u32::MAX.to_le_bytes(), "the format's empty value");
        assert_eq!(row_json(&app.tags, weap, "parts[0].item").unwrap()["state"], "none");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
