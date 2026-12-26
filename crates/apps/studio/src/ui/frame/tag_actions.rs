//! The head's **Tag actions** menu (docs/apps/studio/tag-editing.md, "Tag
//! actions"): plain rows only, each a glyph, its words and its keys, in
//! groups (Open, Copy, Make, Files, Draft) over the tag's facts. A row that
//! needs options ends in `…` and opens a centred dialog; nothing in the
//! menu is a button, a check box or a text box. Where edits reach is the
//! scope chip's menu, not this one.
use super::*;
use crate::app::tag_bundle::{ExportOptions, ImportOptions};
use crate::app::tag_doc::{Access, TagEntry};
use crate::theme::icon;
use crate::ui::tags as sheet;
use crate::ui::tags::keys;

/// A row of the menu, as it answers.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    NewTab,
    Reveal,
    World,
    Beside,
    CopyPath,
    CopyId,
    CopyReference,
    NewFrom,
    Bring,
    Favourite(bool),
    Export,
    Import,
    Checkpoint,
    Restore(String),
}

/// A dialog a row opened.
#[derive(Clone, Debug, PartialEq)]
enum Dialog {
    Export,
    Checkpoint(String),
}

thread_local! {
    static DIALOG: std::cell::RefCell<Option<Dialog>> = const { std::cell::RefCell::new(None) };
}

const EXPORT: &str = "Export a tag###tag-export-dialog";
const CHECKPOINT: &str = "New checkpoint###tag-checkpoint-dialog";

impl Studio {
    /// The menu's rows for the tag of `l` (`t` once its document is read),
    /// `unsaved` changes and in `maps` maps; a pick runs at once or opens
    /// its dialog.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn tag_actions(
        &mut self,
        ui: &Ui,
        app: &mut App,
        l: &frame::Link,
        t: Option<&TagEntry>,
        unsaved: usize,
        maps: Option<usize>,
        actions: &mut Vec<Action>,
    ) {
        let Address::Tag { key, .. } = &l.address else { return };
        let tag = ::workspace::edits::key_text(key);
        let world = !repository(app) && (map_is_visible(app) || app.loaded_halo1().is_some());
        let beside = !home_parked(app);
        let in_world = matches!(&key.group.0, b"scnr" | b"sbsp");
        let editable = t.is_some_and(|t| t.access == Access::Edit);
        let map = app.browsing().or_else(|| app.loaded_map()).map(str::to_owned);
        let checkpoints: Vec<String> = t
            .map(|t| app.checkpoints().iter().filter(|c| c.tag == t.id).map(|c| c.name.clone()).collect())
            .unwrap_or_default();
        let row = |act: Act, id: &str, glyph: &'static str, title: String| controls::MenuItem::new(act, id, glyph, title, "");

        let mut rows = vec![controls::MenuRow::group("Open")];
        if t.is_some() && app.browsing().is_none() {
            rows.push(row(Act::NewTab, "tag-act-new-tab", icon::PLUS, "Open in new tab".into()).shortcut(keys::keys("open_new_tab")).row());
        }
        rows.push(row(Act::Reveal, "tag-act-reveal", icon::TREE, "Reveal in library".into()).shortcut(keys::keys("reveal")).row());
        if in_world && world {
            rows.push(row(Act::World, "tag-act-world", icon::MAP, "Open in World".into()).row());
        }
        // The form has the whole document; only an old editor stands beside
        // the World.
        if world && frame::tab_of(&l.address, &l.lens) != "data" {
            rows.push(row(Act::Beside, "tag-world-beside", icon::MAXIMIZE, "World beside".into()).checked(beside).row());
        }
        rows.push(controls::MenuRow::Rule);
        rows.push(controls::MenuRow::group("Copy"));
        rows.push(row(Act::CopyPath, "tag-act-copy-path", icon::COPY, "Copy path".into()).row());
        if t.is_some() {
            rows.push(row(Act::CopyId, "tag-act-copy-id", icon::BINARY, "Copy tag id".into()).row());
        }
        rows.push(row(Act::CopyReference, "tag-act-copy-ref", icon::BOOKMARK, "Copy as reference".into()).row());
        rows.push(controls::MenuRow::Rule);
        rows.push(controls::MenuRow::group("Make"));
        rows.push(row(Act::NewFrom, "bring-copy", icon::PLUS, "New from this\u{2026}".into()).row());
        if let Some(m) = map.as_deref().filter(|_| app.browsing().is_none()) {
            rows.push(row(Act::Bring, "bring-take", icon::MAP_PLUS, format!("Bring into {m}\u{2026}")).row());
        }
        if let Some(t) = t {
            let on = app.tag_is_favourite(t.id);
            let words = if on { "Remove from favourites" } else { "Add to favourites" };
            rows.push(row(Act::Favourite(!on), "tag-act-favourite", icon::BOOKMARK_PLUS, words.into()).row());
        }
        if let Some(t) = t {
            rows.push(controls::MenuRow::Rule);
            rows.push(controls::MenuRow::group("Files"));
            if app.shown_tags().layout(t.id).is_some() {
                rows.push(row(Act::Export, "tag-export", icon::SAVE, "Export\u{2026}".into()).row());
            }
            if app.browsing().is_none() {
                let why = (!editable).then(|| match t.access {
                    Access::Read(why) | Access::None(why) => why.to_owned(),
                    Access::Edit => String::new(),
                });
                rows.push(row(Act::Import, "tag-import", icon::FOLDER_OPEN, "Import over this tag\u{2026}".into()).off(why).row());
            }
        }
        if editable {
            rows.push(controls::MenuRow::Rule);
            rows.push(controls::MenuRow::group("Draft"));
            rows.push(
                row(Act::Checkpoint, "tag-act-checkpoint", icon::BOOKMARK_PLUS, "New checkpoint\u{2026}".into())
                    .off((unsaved == 0).then_some("No changes to keep"))
                    .row(),
            );
            if checkpoints.is_empty() {
                rows.push(row(Act::Restore(String::new()), "tag-act-restore", icon::UNDO, "Restore checkpoint".into()).off(Some("No checkpoints")).row());
            }
            for (i, name) in checkpoints.iter().enumerate() {
                rows.push(row(Act::Restore(name.clone()), &format!("tag-act-restore-{i}"), icon::UNDO, format!("Restore \u{201c}{name}\u{201d}")).row());
            }
        }
        let picked = controls::rich_rows(ui, &rows, false);
        // The facts, under the rows: size, datum and address; the maps that
        // hold it; the game the tag is for.
        if let Some(t) = t {
            theme::menu_rule(ui, controls::rich_width(ui, &rows));
            let (words, dev) = sheet::facts(app, t);
            let _font = ui.push_font(self.fonts.caption);
            ui.text_colored(theme::FAINT, format!("{words} \u{b7} {:#010x}", t.id.0));
            ui.set_item_tooltip(&dev);
            if let Some(n) = maps.filter(|n| *n > 1) {
                ui.text_colored(theme::FAINT, format!("In {n} maps"));
            }
            ui.text_colored(theme::FAINT, format!("{} Xbox", super::tag_header::foreign_game(app).unwrap_or("Halo 2")));
            if let Some(note) = app.tag_shared_note(t.id) {
                let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + 280.0);
                ui.text_colored(theme::FAINT, format!("Shared: {note}"));
            }
        }
        let Some(act) = picked else { return };
        match act {
            Act::NewTab => {
                if let Some(t) = t {
                    app.dispatch(Action::OpenTagBeside(t.id));
                }
            }
            Act::Reveal => open_in_tags(app, &mut self.library, &l.address),
            Act::World => {
                if let Some(m) = app.browsing() {
                    actions.push(Action::SelectMap(m.into()));
                } else if key.group.0 == *b"scnr" {
                    super::tag_header::select_lens(app, "primary");
                } else {
                    show_map(app);
                }
            }
            Act::Beside => app.frame.world_beside = Some(!beside),
            Act::CopyPath => crate::ui::interact::set_system_text(ui, &tag),
            Act::CopyId => {
                if let Some(t) = t {
                    crate::ui::interact::set_system_text(ui, &format!("{:#010x}", t.id.0));
                }
            }
            Act::CopyReference => {
                let clip = crate::app::interact::Clip::TagPath(format!("tag:{tag}"));
                crate::ui::interact::set_system_text(ui, &clip.to_text());
            }
            Act::NewFrom => crate::ui::bring::open(app, &tag, true),
            Act::Bring => crate::ui::bring::open(app, &tag, false),
            Act::Favourite(on) => {
                if let Some(t) = t {
                    actions.push(Action::Disc(crate::app::disc::DiscAction::Favourite { tag: t.id, on }));
                }
            }
            Act::Export => DIALOG.with(|d| *d.borrow_mut() = Some(Dialog::Export)),
            Act::Import => {
                if let Some(t) = t
                    && let Some(path) = sheet::import_dialog(self.dialogs)
                {
                    actions.push(Action::TagImport { path, options: ImportOptions { target: Some(t.id), skip_missing: false } });
                }
            }
            Act::Checkpoint => DIALOG.with(|d| *d.borrow_mut() = Some(Dialog::Checkpoint(String::new()))),
            Act::Restore(name) => {
                if let Some(t) = t
                    && let Err(e) = app.checkpoint_restore(t.id, &name)
                {
                    app.error(e);
                }
            }
        }
    }

    /// The dialogs a row of the menu opened: Export's two options, and a
    /// checkpoint's name.
    pub(in crate::ui) fn tag_action_dialogs(&mut self, ui: &Ui, app: &mut App, t: Option<&TagEntry>, actions: &mut Vec<Action>) {
        let Some(open) = DIALOG.with(|d| d.borrow().clone()) else { return };
        let Some(t) = t else {
            DIALOG.with(|d| *d.borrow_mut() = None);
            return;
        };
        let mut want = true;
        match open {
            Dialog::Export => {
                let st = &mut self.tags;
                let dialogs = self.dialogs;
                controls::dialog(ui, EXPORT, &mut want, [360.0, 0.0], [440.0, 300.0], || {
                    theme::checkbox(ui, "With referenced tags##tag-export-deps", &mut st.export_dependencies);
                    theme::checkbox(ui, "With resource bytes##tag-export-raw", &mut st.export_resources);
                    ui.spacing();
                    let go = theme::ButtonKind::Primary.draw(ui, "Export\u{2026}###tag-export-go") || controls::enter_pressed(ui);
                    ui.same_line();
                    let cancel = theme::ButtonKind::Secondary.draw(ui, "Cancel###tag-export-cancel");
                    if go && let Some(out) = sheet::export_dialog(dialogs, t) {
                        actions.push(Action::TagExport {
                            tags: vec![t.id],
                            out: Some(out),
                            options: ExportOptions { dependencies: st.export_dependencies, resources: st.export_resources },
                        });
                    }
                    go || cancel
                });
            }
            Dialog::Checkpoint(mut name) => {
                controls::dialog(ui, CHECKPOINT, &mut want, [360.0, 0.0], [440.0, 300.0], || {
                    ui.text_colored(theme::DIM, "A name for the draft as it is now");
                    ui.set_next_item_width(-1.0);
                    let done = ui.input_text("##tag-checkpoint-name", &mut name).enter_returns_true(true).build();
                    let take = theme::ButtonKind::Primary.draw(ui, "Keep###tag-checkpoint-take");
                    ui.same_line();
                    let cancel = theme::ButtonKind::Secondary.draw(ui, "Cancel###tag-checkpoint-cancel");
                    let go = (done || take) && !name.trim().is_empty();
                    if go && let Err(e) = app.checkpoint_add(t.id, name.trim()) {
                        app.error(e);
                    }
                    go || cancel
                });
                if want {
                    DIALOG.with(|d| *d.borrow_mut() = Some(Dialog::Checkpoint(name)));
                }
            }
        }
        if !want {
            DIALOG.with(|d| *d.borrow_mut() = None);
        }
    }
}
