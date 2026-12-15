//! A tag reference's row (docs/apps/studio/editor-tags.md, "The form"): one
//! line, the referenced tag as a well (its group glyph, name and kind; a
//! click is **Choose tag…**), **Open**, and **Clear**, in one of four
//! states ([`State`]): a tag, `None`, a reserved zero shown only as
//! `Unused (0)`, or a missing tag's red well with **Copy**.
//! The pick dialog ([`super::picker`]) lists tags of
//! the allowed kinds. **More** holds **Import...**, which replaces the
//! referenced tag with a bundle's (the Tags tool only, where a file dialog
//! can open); **Clear** sets the reference to no tag, keeping its kind.
//!
//! [`buttons`] is why each is off, for the window and `tag.reference`
//! alike; [`clear_action`] is the command **Clear** and `tag.reference
//! {clear}` both run.
use map::{FourCC, TagId};
use serde_json::{Value, json};
use tags::registry::Kind;
use tags::repo::TagKey;

use super::{Cx, Row, command, picker, reference_jump, row};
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

/// Why every button is off on a reserved zero: the format keeps a zero
/// word there, which names no tag (finding 14).
pub const RESERVED_ZERO: &str = "Unused (0): the format keeps a zero here, never a tag. Shown only.";

/// What a reference's datum names (docs/apps/studio/tag-editing.md,
/// "References"): a tag the map has; no tag (`None`, the format's empty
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

/// Why each of a reference row's four buttons is off, none for one that
/// is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons {
    /// **Choose tag...** opens the pick dialog.
    pub pick: Option<&'static str>,
    pub open: Option<&'static str>,
    pub import: Option<&'static str>,
    pub clear: Option<&'static str>,
}

/// The buttons of a reference to datum `id` (`u32::MAX` for no tag) on a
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
/// names, the row's text, the kinds it takes and why each button is off.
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

impl Cx<'_, '_> {
    /// A reference's well (an L control, [`State`]): the tag's glyph, name
    /// and kind, a click is **Pick**; then **Open** and **Clear** at fixed
    /// x. No tag reads `None`; a reserved zero is a faint `Unused (0)` well
    /// with no buttons; a tag the map lacks is a red well naming its kind
    /// and id, with **Copy** in Open's place. `word` is a tag reference's
    /// kind word.
    pub(super) fn reference(&mut self, r: &Row, groups: &[FourCC], id: u32, word: Option<FourCC>) {
        let ui = self.ui;
        let doc = self.doc;
        let state = State::of(doc, id);
        if state == State::Unused {
            let room = (ui.content_region_avail()[0] - self.trailing).max(1.0);
            {
                let _off = ui.begin_disabled_with_cond(true);
                theme::field_button_faint(ui, "ref-pick", "Unused (0)", theme::Trail::None, room);
            }
            if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
                ui.set_item_tooltip(RESERVED_ZERO);
            }
            return;
        }
        let target = doc.tag(TagId(id));
        let missing = word.map_or_else(|| format!("Missing {id:#010x}"), |g| {
            format!("Missing {}:{id:#010x}", tags::defs::fourcc_text(g))
        });
        let (name, kind) = match target {
            Some(t) => {
                let name = t.name.rsplit('\\').next().unwrap_or(&t.name);
                (name.to_owned(), Some(row::kind_name(doc, t.group)))
            }
            None if id == u32::MAX => ("None".to_owned(), None),
            None => (missing.clone(), None),
        };
        let empty = id == u32::MAX;
        let mut b = buttons(doc, r.read_only, id);
        if b.import.is_none() && !self.st.dialogs {
            b.import = Some(NO_DIALOG);
        }
        let gap = theme::SEGMENT_GAP;
        let has_more = self.form && !empty;
        // A form reserves the menu's slot on every reference row, so Open
        // and Clear keep one column whether the reference is set or empty.
        let more_slot = self.form;
        let padding = 2.0 * theme::space().bar_control_pad;
        let actions_width = ui.calc_text_size("Open")[0] + ui.calc_text_size("Clear")[0]
            + 2.0 * (padding + gap)
            + if more_slot { theme::control_h() + gap } else { 0.0 };
        let room = (ui.content_region_avail()[0] - self.trailing).max(1.0);
        // Keep the path legible in a narrow inspector. Actions wrap to a
        // second line, still aligned with the value column.
        let inline = room >= actions_width + 80.0;
        let field_w = if inline { room - actions_width } else { room };
        let value_x = ui.cursor_pos()[0];
        let full = target.map(|t| format!("{}:{}", tags::defs::fourcc_text(t.group), t.name));
        let fits = full.as_ref().is_some_and(|s| ui.calc_text_size(s)[0] + 42.0 <= field_w);
        let shown = if fits { full.as_deref().unwrap_or(&name) } else { &name };
        {
            let _off = ui.begin_disabled_with_cond(b.pick.is_some());
            let clicked = if empty {
                theme::field_button_faint(ui, "ref-pick", &name, theme::Trail::None, field_w)
            } else {
                let glyph = target.map_or((theme::icon::FILE, theme::FAINT), |t| theme::type_glyph::tag(t.group));
                theme::field_button_glyph(ui, "ref-pick", glyph, shown, kind.as_deref().unwrap_or(""), field_w, 0.0)
            };
            if clicked {
                self.open_picker(r, picker::What::Reference);
            }
        }
        if state == State::Missing {
            // The red well: the map lacks the tag its datum names.
            ui.get_window_draw_list()
                .add_rect(ui.item_rect_min(), ui.item_rect_max(), theme::ERROR)
                .rounding(3.0)
                .build();
        }
        let takes = (!groups.is_empty()).then(|| {
            let kinds: Vec<String> = groups.iter().map(|g| row::kind_name(doc, *g)).collect();
            format!("Field takes {}", kinds.join(", "))
        });
        if let Some(t) = target {
            // The shared card says which tag this is and shows it.
            let note = card_note(takes.as_deref(), b.pick);
            preview::offer(ui, &TagKey::new(t.group, &t.name), &note);
        } else if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
            let mut tip = doc.tag_label(id);
            if let Some(takes) = &takes {
                tip.push_str(&format!(" · {takes}"));
            }
            ui.set_item_tooltip(b.pick.map_or(tip, |why| why.to_owned()));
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
        if inline {
            ui.same_line_with_spacing(0.0, gap);
        } else {
            ui.set_cursor_pos_x(value_x);
        }
        // A missing tag's Copy takes Open's place: its kind and id, to look
        // for it elsewhere.
        if state == State::Missing {
            if command(ui, "Copy##ref-copy", None, "Copy the missing tag's kind and id") {
                crate::ui::interact::set_system_text(ui, missing.trim_start_matches("Missing "));
            }
        }
        let open = state != State::Missing
            && command(ui, "Open##ref-open", b.open, "Open the referenced tag · Cmd-click or middle-click opens a new tab");
        let middle = state != State::Missing
            && b.open.is_none()
            && ui.is_item_clicked_with_button(dear_imgui_rs::MouseButton::Middle);
        if (open || middle)
            && let Some(target) = target
        {
            // Its tab through App::go (the inspector: along its trail, with
            // Back to return); or, Cmd-clicked, in a tab beside this one.
            let io = ui.io();
            if middle || io.key_ctrl() || io.key_super() {
                self.actions.push(Action::OpenTagBeside(target.id));
            } else {
                let jump = reference_jump(doc, self.trail, &self.prefix, &r.field.name, target.id, self.st.browsing);
                self.actions.push(jump);
            }
        }
        ui.same_line_with_spacing(0.0, gap);
        if command(
            ui,
            "Clear##ref-clear",
            b.clear,
            "Set the reference to no tag",
        ) && let Some((to, bytes)) = cleared(&r.field.kind, r.address)
        {
            self.actions.push(Action::Tag(TagAction::Write(TagWrite {
                tag: self.tag,
                address: to,
                bytes,
                label: format!("Clear {}", r.field.name),
                merge: None,
            })));
            self.actions.push(Action::Tag(TagAction::Seal));
        }
        if has_more {
            ui.same_line_with_spacing(0.0, gap);
            if theme::inset_dots(ui, "ref-more", "Import over the target", theme::control_h()) {
                crate::ui::controls::open_popup_below(ui, "ref-more-list");
            }
        } else if more_slot && inline {
            ui.same_line_with_spacing(0.0, gap);
            ui.dummy([theme::control_h(), theme::control_h()]);
        }
        if !fits && let Some(full) = &full {
            ui.set_cursor_pos_x(value_x);
            let _wrap = ui.push_text_wrap_pos(value_x + room);
            ui.text_disabled(full);
            if ui.is_item_clicked_with_button(dear_imgui_rs::MouseButton::Right) {
                crate::ui::interact::set_system_text(ui, full);
            }
            ui.set_item_tooltip("Right-click to copy the full tag name");
        }
        if !has_more {
            return;
        }
        let Some(_menu) = crate::ui::controls::begin_popup_below(ui, "ref-more-list") else {
            return;
        };
        if menu_row(ui, "Choose tag...##ref-choose", b.pick, "Pick another tag: search by name, path or kind") {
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
        ui.separator();
        if menu_row(
            ui,
            "Import...##ref-import",
            b.import,
            "Replace the tag it names with a bundle's: one undo step",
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
    }
}

/// One row of the reference menu: off with `why` on hover when it cannot
/// run. True when clicked.
fn menu_row(ui: &dear_imgui_rs::Ui, label: &str, why: Option<&'static str>, tip: &str) -> bool {
    let clicked = {
        let _off = ui.begin_disabled_with_cond(why.is_some());
        ui.selectable_config(label).build()
    };
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.set_item_tooltip(why.unwrap_or(tip));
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

    /// The invented weapon's first part names the kit and its second no
    /// tag: the buttons of each, a clear as one undo step, and nothing to
    /// do for a reference already cleared.
    #[test]
    fn a_reference_row_has_four_buttons_and_clear_is_one_step() {
        let dir = std::env::temp_dir().join(format!("h2studio-reference-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let kit = scenario_edit::fixture::id(3);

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
