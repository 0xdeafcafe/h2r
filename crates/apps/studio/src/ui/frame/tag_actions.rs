//! The **whole tag** menu (docs/apps/studio/tag-editing.md, "The tag sheet"):
//! plain rows in groups (Open, Copy, Make, Files, Draft) over the tag's
//! facts. A row that needs options ends in `…` and opens a centred dialog
//! ([`Studio::tag_action_dialogs`]). Where edits reach is **Edits apply
//! to** on the bar, not this menu.
use super::*;
use map::TagId;

use crate::app::tag_bundle::{ExportOptions, ImportOptions};
use crate::app::tag_doc::{Access, TagEntry};
use crate::ui::kit::button::check;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::tags as sheet;
use crate::ui::tags::keys;

thread_local! {
    /// The tag that is taken out as a file, while its dialog is open.
    static EXPORTS: std::cell::Cell<Option<TagId>> = const { std::cell::Cell::new(None) };
}

const EXPORT: &str = "Take out as a file###tag-export-dialog";

/// Ask what goes with tag `id` into a file, then where the file goes.
pub(in crate::ui) fn ask_export(id: TagId) {
    EXPORTS.set(Some(id));
}

impl Studio {
    /// The menu's rows for the tag of `l` (`t` once its document is read),
    /// with `unsaved` changes and in `maps` levels.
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
        let beside = app.frame.world_beside != Some(false) && app.frame.panes.layout("tag").shows("world", crate::app::panes::Place::Right);
        let in_world = matches!(&key.group.0, b"scnr" | b"sbsp");
        let editable = t.is_some_and(|t| t.access == Access::Edit);
        let browsing = app.browsing().map(str::to_owned);
        let copy = |text: &str| crate::ui::interact::set_system_text(ui, text);

        if l.lens == "primary" && matches!(&key.group.0, b"snd!" | b"lsnd" | b"udlg" | b"sbsp") {
            use crate::ui::console::TagRequest;
            let can_open = t.is_none().then_some("Open a level containing this tag first");
            let label = if unsaved > 0 { format!("Changes ({unsaved})") } else { "Changes".to_owned() };
            if MenuRow::new("tag-show-changes", &label).icon(Icon::Undo).does("Shows the Changes pane beside the form").off(can_open).show(ui) {
                crate::ui::screens::tag::show(app, "changes");
            }
            if MenuRow::new("tag-show-live", "Running game").icon(Icon::Controller).does("Shows live objects made from this tag").off(can_open).show(ui) {
                crate::ui::screens::tag::show(app, "live");
            }
            menu::rule(ui);
            let request = TagRequest::current(app);
            let chip = request.chip_width(ui);
            let compact = TagRequest::width_as(ui, false) + chip > ui.window_size()[0];
            request.draw_as(ui, compact, chip, actions);
            menu::rule(ui);
        }
        menu::group(ui, "Open");
        if let Some(t) = t.filter(|_| browsing.is_none())
            && MenuRow::new("tag-act-new-tab", "Open in a new tab").does("Keeps this one too").icon(Icon::New).key(keys::bound("open_new_tab")).show(ui)
        {
            app.dispatch(Action::OpenTagBeside(t.id));
        }
        if MenuRow::new("tag-act-reveal", "Show in the Library").does("Goes to the tag in the list of tags").icon(Icon::Folder).key(keys::bound("reveal")).show(ui) {
            open_in_tags(app, &mut self.library, &l.address);
        }
        if in_world && world && MenuRow::new("tag-act-world", "Open in the World").does("Shows the level this tag is of").icon(Icon::Level).show(ui) {
            if let Some(m) = &browsing {
                actions.push(Action::SelectMap(m.clone()));
            } else if key.group.0 == *b"scnr" {
                super::tag_header::select_lens(app, "primary");
            } else {
                show_map(app);
            }
        }
        let no_level = (!app.session.is_open()).then_some("Open the level first that this sky is for");
        if key.group.0 == *b"sky "
            && MenuRow::new("tag-act-skybox", "Take apart in the level")
                .does("Gives the open level this sky with each part of it a piece, to move, hide, copy or take out")
                .icon(Icon::Sky)
                .off(no_level)
                .show(ui)
        {
            actions.push(Action::Sky(crate::app::sky_list::SkyAction::Take { map: browsing.clone(), path: Some(key.path.clone()) }));
        }
        if world && key.group.0 == *b"sbsp" && l.lens == "primary"
            && MenuRow::new("tag-world-beside", "World beside").does("Keeps the level in view at the tag's side").mark(beside).show(ui)
        {
            app.frame.world_beside = Some(!beside);
            if !beside {
                let layout = app.frame.panes.edit("tag");
                let place = layout.place("world", crate::app::panes::Place::Right);
                layout.show("world", place);
            }
        }

        menu::rule(ui);
        menu::group(ui, "Copy");
        if MenuRow::new("tag-act-copy-path", "Copy path").does("Copies its class and its path").icon(Icon::Copy).show(ui) {
            copy(&tag);
        }
        if let Some(t) = t
            && MenuRow::new("tag-act-copy-id", "Copy tag id").does("Copies the number the level knows it by").icon(Icon::Copy).show(ui)
        {
            copy(&format!("{:#010x}", t.id.0));
        }
        if MenuRow::new("tag-act-copy-ref", "Copy as reference").does("Copies it to paste into a field that takes a tag").icon(Icon::Reference).show(ui) {
            copy(&crate::app::interact::Clip::TagPath(format!("tag:{tag}")).to_text());
        }

        menu::rule(ui);
        menu::group(ui, "Make");
        if MenuRow::new("bring-copy", "New from this\u{2026}").does("Copies the tag to a path of its own").icon(Icon::Duplicate).show(ui) {
            crate::ui::bring::open(app, &tag, true);
        }
        if let Some(m) = app.loaded_map().filter(|_| browsing.is_none()).map(str::to_owned)
            && MenuRow::new("bring-take", &format!("Bring into {m}\u{2026}")).does("Copies the tag and what it uses in from another level").icon(Icon::Insert).show(ui)
        {
            crate::ui::bring::open(app, &tag, false);
        }
        if let Some(t) = t {
            let on = app.tag_is_favourite(t.id);
            if MenuRow::new("tag-act-favourite", "Favourite").does("Lists it under Favourites in the Library").icon(Icon::Star).mark(on).show(ui) {
                actions.push(Action::Disc(crate::app::disc::DiscAction::Favourite { tag: t.id, on: !on }));
            }

            menu::rule(ui);
            menu::group(ui, "Files");
            let none = app.shown_tags().layout(t.id).is_none().then_some("Its class is not known, so its data cannot be followed");
            if MenuRow::new("tag-export", "Take out as a file\u{2026}").does("Writes the tag to a file of its own").icon(Icon::Upload).off(none).show(ui) {
                ask_export(t.id);
            }
            let why = match t.access {
                _ if browsing.is_some() => Some("Open the level itself first"),
                Access::Read(why) | Access::None(why) => Some(why),
                Access::Edit => None,
            };
            if MenuRow::new("tag-import", "Read over this tag\u{2026}").does("Replaces the tag with one from a file").icon(Icon::Download).off(why).show(ui)
                && let Some(path) = sheet::import_dialog(self.dialogs)
            {
                actions.push(Action::TagImport { path, options: ImportOptions { target: Some(t.id), skip_missing: false } });
            }
        }

        if let Some(t) = t.filter(|_| editable) {
            menu::rule(ui);
            sheet::keep::rows(ui, app, t.id, unsaved);
        }

        // The facts, under the rows.
        let Some(t) = t else { return };
        menu::rule(ui);
        let (words, _) = sheet::facts(app, t);
        menu::group(ui, &format!("{words} \u{b7} {:#010x}", t.id.0));
        let game = super::tag_header::foreign_game(app).unwrap_or("Halo 2");
        menu::group(ui, &maps.filter(|n| *n > 1).map_or_else(|| game.to_owned(), |n| format!("{game}, in {n} levels")));
        if let Some(note) = app.tag_shared_note(t.id) {
            menu::group(ui, &format!("Shared: {note}"));
        }
    }

    /// The dialogs a row opened: what goes with a tag into its file, and a
    /// kept tag's name. Drawn once a frame, over whatever page asked.
    pub(in crate::ui) fn tag_action_dialogs(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        sheet::keep::draw(ui, app);
        let Some(id) = EXPORTS.get() else { return };
        let Some(t) = app.shown_tags().tag(id).cloned() else {
            EXPORTS.set(None);
            return;
        };
        let mut want = true;
        let st = &mut self.tags;
        let dialogs = self.dialogs;
        crate::ui::kit::dialog::Dialog::new(EXPORT).lead(&format!("Include these with *{}*.", t.name)).show(ui, &mut want, |d| {
            d.body(|| {
                let used = Tip::new("The tags it uses", "Writes every tag it refers to, and what they refer to");
                check(ui, "tag-export-deps", &used, &mut st.export_dependencies, false, None);
                let data = Tip::new("Its pictures, sounds and models", "Writes the data kept outside the tag too");
                check(ui, "tag-export-raw", &data, &mut st.export_resources, false, None);
            });
            let foot = d.action("tag-export", "Choose the file\u{2026}", false, None);
            if foot == Some(true)
                && let Some(out) = sheet::export_dialog(dialogs, &t)
            {
                actions.push(Action::TagExport {
                    tags: vec![id],
                    out: Some(out),
                    options: ExportOptions { dependencies: st.export_dependencies, resources: st.export_resources },
                });
            }
            foot.is_some()
        });
        if !want {
            EXPORTS.set(None);
        }
    }
}
