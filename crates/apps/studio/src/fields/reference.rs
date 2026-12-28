//! A reference is one line: its class's icon, its whole path, then open,
//! pick and clear. A press on the path picks another; Import lives in the
//! row menu (docs/apps/studio/tag-fields.md, "Choices, switches and references").
//! A reserved zero is shown only. A missing target shows the kind and id
//! it asks for.
//!
//! [`buttons`] gives the availability of the four actions for both the
//! window and `tag.reference`. Both use [`clear_action`] to clear the
//! datum in one undo step without changing the kind word.
use map::{FourCC, TagId};
use serde_json::{Value, json};
use tags::registry::Kind;
use tags::repo::TagKey;

use super::{Cx, Row, picker, reference_jump, row, rows};
use crate::app::interact::{LinkField, Payload, Target};
#[cfg(feature = "native")]
use crate::app::tag_bundle::ImportOptions;
use crate::app::{Action, TagAction, TagDoc, TagWrite, tag_api};
use crate::theme;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{ActionBounds, LinkActions, TagField, TagHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tips::Tip;
use crate::ui::tags::preview;
use dear_imgui_rs::MouseButton;

/// Why Open, Import and Clear are off on a reference to no tag.
pub const NO_TAG: &str = "The reference names no tag.";
/// Why Open and Import are off on a reference to a tag the map lacks.
pub const MISSING: &str = "The tag it names is not in this level.";
/// Why Import is off where no file dialog can open.
pub const NO_DIALOG: &str = "Import a bundle over the tag from the Tags tool, or with tag.import.";

/// Why Import is off in the browser.
#[cfg(not(feature = "native"))]
const NOT_IN_BROWSER: &str = "Not in the browser: a bundle is a folder of files, which the page cannot open. Import it in h2studio.";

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
        "placeholder": empty_label(doc, groups),
        "kinds": kinds,
        "buttons": { "pick": b.pick, "open": b.open, "import": b.import, "clear": b.clear },
    }))
}

pub(super) fn group_words(doc: &TagDoc, groups: &[FourCC]) -> String {
    groups.iter().map(|g| match &g.0 {
        b"unic" => "text list".to_owned(),
        b"hmt " => "message list".to_owned(),
        b"snd!" => "sound".to_owned(),
        b"lsnd" => "looping sound".to_owned(),
        _ => row::kind_name(doc, *g).to_lowercase(),
    }).collect::<Vec<_>>().join(" or ")
}

fn empty_label(doc: &TagDoc, groups: &[FourCC]) -> String {
    if groups.is_empty() { "Any tag".into() } else { format!("No {}", group_words(doc, groups)) }
}

/// The file a bundle is imported from: the Tags tool's own dialog.
#[cfg(feature = "native")]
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

/// What the field shows for datum `id`: the tag's whole path, nothing for
/// no tag, else what the level lacks.
fn shown_path(doc: &TagDoc, id: u32, word: Option<FourCC>) -> String {
    match State::of(doc, id) {
        State::None => String::new(),
        State::Unused => "Unused (0)".into(),
        State::Missing => missing_id(id, word),
        State::Set => doc.tag(TagId(id)).map_or_else(String::new, |t| t.name.clone()),
    }
}

/// The name shown in a reference well. Drag and hover use the full path.
pub(super) fn caption(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

impl Cx<'_, '_> {
    /// One line: the class's icon, the tag's name, then open, pick and clear. A
    /// missing target has an error line and a note under it; a reserved
    /// zero is shown only.
    pub(super) fn reference(
        &mut self,
        r: &Row,
        groups: &[FourCC],
        id: u32,
        word: Option<FourCC>,
        width: f32,
    ) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let doc = self.doc;
        let state = State::of(doc, id);
        let path = shown_path(doc, id, word);
        if state == State::Unused {
            self.shown_only(r, &path, "Reserved zero, shown only");
            return None;
        }
        let target = doc.tag(TagId(id)).filter(|_| state == State::Set);
        let b = buttons(doc, r.read_only, id);
        let class = target.map(|t| t.group).or(word).map(tags::defs::fourcc_text).unwrap_or_default();
        let kinds = if groups.is_empty() { "Field takes any tag".to_owned() } else { format!("Field takes {}", group_words(doc, groups)) };
        let facts = card_note(Some(&kinds), b.pick);
        let off = b.pick.map(|why| why.trim_end_matches('.'));
        let active = drag::link_source().is_some_and(|from| {
            from.path == r.path && doc.tag(self.tag).is_some_and(|entry| {
                entry.group == from.tag.group && entry.name == from.tag.path
            })
        });
        let target_words = || {
            if groups.len() != 1 {
                "Let go on a tag".to_owned()
            } else {
                let kind = group_words(doc, groups);
                let article = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
                format!("Let go on {article} {kind}")
            }
        };
        let name = if active { target_words() } else if state == State::None { empty_label(doc, groups) } else { caption(&path).to_owned() };
        let icon = target.map(|t| t.group).or_else(|| groups.first().copied())
            .map_or(Icon::Label, crate::ui::tags::class::icon);
        let field = TagField {
            id: "ref",
            tip: Tip::new(&r.label, rows::does(r)).note(&facts),
            icon,
            path: &path,
            class: &class,
            missing: state == State::Missing,
            takes: &[],
            width,
            change: self.change(r),
            off,
        };
        let sound = target.filter(|t| matches!(&t.group.0, b"snd!" | b"lsnd"));
        let mut bounds = ActionBounds::default();
        let mut played = false;
        let mut play = || played = true;
        let hit = field.show_linked(ui, &name, &mut bounds, LinkActions {
            active,
            play: sound.is_some().then_some(&mut play as &mut dyn FnMut()),
            start: &mut |at| {
            if at.held && let Some(from) = LinkField::new(doc, self.st.link_map.as_deref(), self.tag, &r.path) {
                drag::carry(ui, at, || Carried {
                    what: Cargo::Link(from),
                    name: target_words(),
                    icon,
                    picture: None,
                    count: 1,
                });
            }
            },
        });
        let open_part = 1 + usize::from(sound.is_some());
        let clear_part = open_part + 1;
        let link_part = if state == State::None { 1 } else { clear_part + 1 };
        for (part, tool) in [(1, bounds.play), (open_part, bounds.open), (clear_part, bounds.clear), (link_part, bounds.link)] {
            if let Some(tool) = tool {
                self.part(r, part, tool);
            }
        }
        let part = self.part_pressed(r);
        let opening = self.row_key(r, "open");
        if let Some(sound) = sound && (played || part == Some(1) && !opening) {
            self.st.play_reference = Some(sound.id);
        }
        let hit = hit.or(if opening {
            b.open.is_none().then_some(TagHit::Open)
        } else {
            match part {
                Some(i) if i == link_part && b.pick.is_none() => Some(TagHit::Pick),
                Some(i) if i == open_part && b.open.is_none() => Some(TagHit::Open),
                Some(i) if i == clear_part && b.clear.is_none() => Some(TagHit::Clear),
                _ => None,
            }
        });
        // TagField leaves its name as the last item, with the tools outside it.
        if let Some(t) = target {
            preview::offer(ui, &TagKey::new(t.group, &t.name), &facts);
            if ui.is_item_clicked_with_button(MouseButton::Middle) {
                self.actions.push(Action::OpenTagBeside(t.id));
            }
        }
        match hit {
            Some(TagHit::Pick) if b.pick.is_none() => self.open_picker(r, picker::What::Reference),
            Some(TagHit::Open) => {
                if let Some(target) = target {
                    let io = ui.io();
                    self.actions.push(if io.key_ctrl() || io.key_super() {
                        Action::OpenTagBeside(target.id)
                    } else {
                        reference_jump(doc, None, &self.prefix, &r.field.name, target.id, self.st.browsing)
                    });
                }
            }
            Some(TagHit::Clear) => {
                if let Ok(Some(action)) = clear_action(doc, self.tag, &r.path) {
                    self.actions.push(Action::Tag(action));
                    self.actions.push(Action::Tag(TagAction::Seal));
                }
            }
            _ => {}
        }
        if let Some(area) = bounds.well {
            let (min, max) = area.corners();
            let rect = crate::ui::kit::popup_anchor::Rect { min, max };
            self.st.reference_anchor = Some((self.tag, r.address, rect));
            if let Some(open) = &mut self.st.pick
                && open.tag == self.tag && open.address == r.address
            {
                open.anchor = Some(rect);
            }
            if drag::linking() {
                let map = self.st.link_map.as_deref();
                if let Some(from) = drag::link_target(ui, min, max, |from| {
                    if from.map.as_deref() != map {
                        return Err("That field belongs to another level".into());
                    }
                    from.prepare(doc, TagId(id)).map(|(_, words)| words)
                }) {
                    self.actions.push(Action::Drop { payload: Payload::Link(from), target: Target::Field { tag: self.tag, path: r.path.clone() } });
                }
            } else if drag::carrying()
                && let Some(from) = LinkField::new(doc, self.st.link_map.as_deref(), self.tag, &r.path)
                && let Some((class, path)) = drag::tag_link_target(ui, min, max, |class, path| {
                    if let Some(why) = b.pick {
                        return Err(why.to_owned());
                    }
                    let group = tags::defs::parse_fourcc(class).ok_or("This item does not have a tag kind")?;
                    let to = tag_api::find_key(doc, &TagKey::new(group, path)).ok_or("Bring this tag into the level to link it")?;
                    from.prepare(doc, to).map(|(_, words)| words)
                })
            {
                self.actions.push(Action::Drop { payload: Payload::Link(from), target: Target::Tag(format!("tag:{class}:{path}")) });
            }
        }
        (state == State::Missing).then(|| (MISSING.to_owned(), theme::ERROR))
    }

    /// The reference's commands share the row menu.
    pub(super) fn reference_menu(&mut self, r: &Row) {
        let ui = self.ui;
        let Some(bytes) = self.doc.read(self.tag, r.address, r.field.kind.width()) else { return };
        let Some(id) = datum(&r.field.kind, &bytes) else { return };
        let doc = self.doc;
        #[cfg(feature = "native")]
        let target = doc.tag(TagId(id));
        let mut b = buttons(self.doc, r.read_only, id);
        #[cfg(not(feature = "native"))]
        MenuRow::new("ref-import", "Import...").does("Replaces this tag from a bundle in one undo step").icon(Icon::Package).off(Some(NOT_IN_BROWSER)).show(ui);
        if b.import.is_none() && !self.st.dialogs {
            b.import = Some(NO_DIALOG);
        }
        if MenuRow::new("ref-choose", "Choose tag...").does("Picks another tag by name, path or kind").icon(Icon::Search).off(b.pick).show(ui) {
            self.open_picker(r, picker::What::Reference);
        }
        let clear = clear_action(doc, self.tag, &r.path);
        let why = b.clear.or_else(|| clear.as_ref().err().map(String::as_str));
        if MenuRow::new("ref-clear", "Clear").does("Sets the reference to no tag").icon(Icon::Close).off(why).show(ui)
            && let Ok(Some(action)) = clear
        {
            self.actions.push(Action::Tag(action));
            self.actions.push(Action::Tag(TagAction::Seal));
        }
        #[cfg(feature = "native")]
        if MenuRow::new("ref-import", "Import...").does("Replaces this tag from a bundle in one undo step").icon(Icon::Package).off(b.import).show(ui)
            && let Some(target) = target.map(|t| t.id)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_tests;

    #[test]
    fn the_card_note_says_the_kinds_and_the_refusal() {
        assert_eq!(card_note(Some("Field takes bitmap"), Some("Shown only.")), "Field takes bitmap\nShown only.");
        assert_eq!(card_note(None, None), "");
    }

    /// The well shows the last name and keeps the full path. Commands respect read-only and
    /// missing targets. Clear keeps the kind and takes one undo step.
    #[test]
    fn a_reference_keeps_its_path_and_menu_clear_is_one_step() {
        let dir = std::env::temp_dir().join(format!("h2studio-reference-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let kit = scenario_edit::fixture::id(3);

        assert_eq!(shown_path(&app.tags, kit.0, None), "objects\\test\\kit");
        assert_eq!(caption(&shown_path(&app.tags, kit.0, None)), "kit");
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

        assert_eq!(shown_path(&app.tags, u32::MAX, None), "");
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
        assert_eq!(shown_path(&app.tags, 0x1234_5678, None), "0x12345678");
        assert_eq!(
            shown_path(&app.tags, 0x1234_5678, Some(FourCC(*b"itmc"))),
            "itmc:0x12345678"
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
        assert_eq!(shown_path(&app.tags, 0, None), "Unused (0)");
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
