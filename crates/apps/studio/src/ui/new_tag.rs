//! New tag (docs/apps/studio/new-asset.md, "New tag"): the one dialog every
//! entry point opens, prefilled from where it was opened
//! ([`crate::app::assets::NewTagContext`]). It creates a package-authored
//! tag and opens it through `App::go`.
use super::kit::button::{Button, Tone};
use super::kit::{dialog::{Body, Choice, Dialog, Foot}, field::{Combo, TextField}, icon::Icon};
use super::kit::{pane::window::RightRoom, tokens::size};
use crate::theme;
use crate::ui::kit::tips;
use dear_imgui_rs::Ui;

use crate::app::assets::{CopyRefusal, NewTagContext, NewTagDraft, NewTagScope, NewTagWritten, new_tag_path};
use crate::app::new_asset::keep_words;
use crate::app::{Action, App, kinds};

pub(super) const POPUP: &str = "New###create-tag";

/// Open New tag for `scope` with the page in front's context: the package
/// it writes to, and the folder and type of the tag it shows. A header's
/// New button opens it here.
pub(in crate::ui) fn open(app: &mut App, scope: NewTagScope) {
    let context = app.new_tag_context();
    open_with(app, scope, context);
}

/// Open New tag for `scope` with an entry point's own `context` (the Tags
/// home's selected tag), the package in front filling what it leaves out.
pub(in crate::ui) fn open_with(app: &mut App, scope: NewTagScope, mut context: NewTagContext) {
    if context.package.is_none() {
        context.package = app.new_tag_context().package;
    }
    app.open_new_tag(scope, context);
}

pub(super) fn modal(ui: &Ui, app: &mut App, _actions: &mut Vec<Action>) {
    let Some(mut draft) = app.edits.new_tag.take() else { return };
    let mut shown = true;
    let mut switch = None;
    Dialog::new(POPUP).creation().show(ui, &mut shown, |d| {
        if let Some(written) = draft.written.clone() {
            return written_view(ui, d, app, &mut draft, &written);
        }
        let mut reason = None;
        let mut asked = String::new();
        d.body(|| {
            d.categories("new", &super::new_map_dialog::ROUTES, 1, |route| {
                if route != 1 {
                    switch = Some(route);
                    return;
                }
                let _inset = RightRoom::new(ui, size::dialog_inset());
                let reviewed = d.form("Tag path", |width| {
                    let tip = tips::Tip::new("Tag path", "The folders and name of the new tag, with \\ between them");
                    let field = TextField::new("create-tag-path", tip, "Tag path", width);
                    let changed = if draft.caret_end {
                        field.show_at_end(ui, &mut draft.path, &mut draft.caret_end)
                    } else {
                        field.select_all().show(ui, &mut draft.path)
                    };
                    d.reviewed("create-tag-path", changed)
                });
                let mut groups: Vec<_> = draft.scope.groups()
                    .filter(|g| draft.allowed_groups.as_ref().is_none_or(|allowed| allowed.contains(g)))
                    .map(|g| (kinds::kind(g).label, group_label(g), g))
                    .collect();
                groups.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
                let options: Vec<_> = groups.iter().map(|(group, label, _)| (*group, label.as_str())).collect();
                let current = groups.iter().position(|g| g.2 == draft.group).unwrap_or_default();
                let choice = Choice { id: "create-tag-group", label: "Tag type", tip: "The kind of tag to create", icon: Icon::Layers };
                if let Some(i) = choice.show(d, &options, current, &mut draft.query) {
                    if draft.path == crate::app::assets::example_tag_path(draft.group) {
                        draft.path = crate::app::assets::example_tag_path(groups[i].2);
                    }
                    draft.group = groups[i].2;
                }
                applies_to(ui, d, app, &mut draft);
                let path = new_tag_path(&draft.path, draft.group);
                d.destination_slot();
                draft.destination.draw(ui, app, d, &mut draft.package);
                let blocked = draft.destination.blocked(&draft.package);
                // The disk check follows the current inputs, including a selection made
                // this frame. The write rechecks them in case another editor got there
                // first. A refusal of the inputs turns Create off; a failure of the
                // disk or the package does not, and Retry checks again.
                asked = format!("{} {} {} {}", draft.scope.choice_label(), draft.package, draft.group, draft.path);
                if blocked.is_some() || path.is_err() {
                    draft.checked = None;
                    draft.failure = None;
                } else if draft.checked.as_ref().is_none_or(|(last, _)| *last != asked) {
                    draft.failure = None;
                    let result = app.new_tag_ready(&draft.scope, &draft.package, draft.group, &draft.path).map(|_| ());
                    // A failed preflight is retried by Create. Only a failed
                    // write should turn the main action into Retry.
                    if matches!(result, Err(CopyRefusal::Failed(_))) {
                        draft.checked = Some((asked.clone(), None));
                    } else {
                        settle(&mut draft, asked.clone(), result);
                    }
                }
                let refusal = draft.checked.as_ref().and_then(|(_, why)| why.as_deref());
                reason = path.as_ref().err().map(String::as_str).or(blocked).or(refusal).map(str::to_owned);
                if let Some(why) = draft.failure.as_deref() {
                    d.form("", |_| crate::ui::states::failed(ui, "ick could not write the tag", why));
                } else if reviewed && let Some(why) = path.as_ref().err().map(String::as_str).or(refusal) {
                    d.form("", |_| d.error(why));
                }
            });
        });
        if switch.is_some() {
            return true;
        }
        let submit = if draft.failure.is_some() { "Retry" } else { "Create tag" };
        let go = Button::new("create-tag-submit", submit, "Writes the tag to the package and opens it")
            .tone(Tone::Primary)
            .off(reason.as_deref());
        let cancel = Button::new("create-tag-cancel", "Cancel", "Closes this without making a tag");
        match d.buttons(&[(Foot::Does, go), (Foot::Leaves, cancel)]) {
            Some(Foot::Does) => {}
            Some(_) => return true,
            None => return false,
        }
        // Create and Retry both check afresh before they write.
        match app.submit_new_tag(&draft.scope, &draft.package, draft.group, &draft.path) {
            Ok(made) => match made.written(&draft.package) {
                // Written and open: the dialog's work is done.
                None => return true,
                // Written, not open: the dialog says where it is.
                Some(written) => draft.written = Some(written),
            },
            Err(error) => settle(&mut draft, asked, Err(error)),
        }
        false
    });
    if let Some(route) = switch {
        app.dialogs.tag_draft = Some(draft);
        let mut form = app.dialogs.level_draft.take().unwrap_or_default();
        form.route = route;
        app.dialogs.new_map = Some(form);
    } else if shown {
        app.edits.new_tag = Some(draft);
    } else {
        app.forget_new_drafts();
        app.cancel_new_tag();
    }
}

/// Records a check or a write of `asked`: a refusal of the inputs as
/// `checked`, a failure of the disk or the package as `failure`.
fn settle(draft: &mut NewTagDraft, asked: String, result: Result<(), CopyRefusal>) {
    match result {
        Ok(()) => {
            draft.checked = Some((asked, None));
            draft.failure = None;
        }
        Err(CopyRefusal::Failed(why)) => {
            draft.checked = Some((asked, None));
            draft.failure = Some(why);
        }
        Err(refusal) => {
            draft.checked = Some((asked, Some(keep_words(&refusal))));
            draft.failure = None;
        }
    }
}

/// **Applies to**: where the tag's edits reach. A choice when the scope
/// it opened on has another valid one (every scenario, or one map), else
/// a line.
fn applies_to(ui: &Ui, d: &Body<'_>, app: &App, draft: &mut NewTagDraft) {
    let choices = draft.scope.choices(app.loaded_map());
    let labels: Vec<String> = choices.iter().map(NewTagScope::choice_label).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let at = choices.iter().position(|c| *c == draft.scope).unwrap_or(0);
    d.form("Applies to", |width| {
        let tip = tips::Tip::new("Applies to", "The levels that use the tag when the package is built");
        let off = (choices.len() == 1).then_some("This tag has one scope");
        if let Some(i) = Combo::new("create-tag-scope", tip, labels[at], width).off(off).choose(ui, &labels, at) {
            draft.scope = choices[i].clone();
        }
    });
}

/// A tag Create wrote that did not open: its package and file, why, then
/// **Open again**, **Reveal in package** and **Close**. Whether to close.
fn written_view(ui: &Ui, d: &Body<'_>, app: &mut App, draft: &mut NewTagDraft, written: &NewTagWritten) -> bool {
    d.body(|| {
        d.note("The tag is saved. It could not be opened.");
        crate::ui::kit::words::readout(ui, &format!("{} is in {}", written.tag, written.package), Some(theme::OK));
        crate::ui::kit::words::note(ui, &written.file.display().to_string(), None);
        crate::ui::states::failed(ui, "It did not open", &written.why);
    });
    let open = Button::new("create-tag-open-again", "Open again", "Tries to open the tag once more").tone(Tone::Primary);
    let reveal = Button::new("create-tag-reveal", "Reveal in package", "Shows the tag's file in the package");
    let close = Button::new("create-tag-close", "Close", "Closes this. The tag stays in the package");
    let picked = d.buttons(&[(Foot::Does, open), (Foot::Other, reveal), (Foot::Leaves, close)]);
    if picked == Some(Foot::Other) {
        app.new_tag_reveal(written);
    }
    if picked == Some(Foot::Does) {
        match app.new_tag_open_again(written) {
            Ok(()) => return true,
            Err(why) => {
                if let Some(w) = draft.written.as_mut() {
                    w.why = why;
                }
            }
        }
    }
    picked == Some(Foot::Leaves)
}

fn group_label(group: map::FourCC) -> String {
    let name = kinds::extension(group).replace('_', " ");
    format!("{} ({})", name, kinds::group_id(group))
}

#[cfg(test)]
mod tests {
    use crate::app::assets::{NewTagContext, NewTagScope, new_tag_path};
    use crate::headless::Headless;
    use crate::script::Step;

    #[test]
    fn new_tag_picker_layout_audit() {
        use crate::headless::ONE_CONTEXT;
        use crate::script::Button;
        use crate::theme::{self, Theme};
        use crate::ui::kit::audit;
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let temp = crate::app::map_cards_tests::Temp::new("new-tag-pickers");
        let click = |id: &str| Step::Click(id.into(), Button::Left);
        for palette in [Theme::Dark, Theme::Light] {
            let _shot = theme::photograph(palette);
            for width in [1000.0, 1440.0] {
                let size = [width, 800.0];
                let Ok(mut h) = Headless::new(size, 1.0) else { return };
                let mut app = crate::App::new();
                app.set_data_root(temp.0.join("data"));
                app.open_new_tag(NewTagScope::Repository, NewTagContext::default());
                h.frames(&mut app, 4).unwrap();
                let before = app.edits.new_tag.as_ref().unwrap().path.clone();
                assert!(h.scene.find("##destination-name").is_err());
                h.step(&mut app, &click("###create-tag-group")).unwrap();
                h.scene.find("##create-tag-group-search").unwrap();
                audit::forms().assert_aligned();
                h.step(&mut app, &click("###create-tag-group-cancel")).unwrap();
                h.step(&mut app, &click("###destination-package")).unwrap();
                h.step(&mut app, &click("###menu-destination-package-0")).unwrap();
                let audit = audit::forms();
                audit.assert_aligned();
                let (_, _, _, expected, actual) = audit.rows.iter()
                    .find(|r| r.0.contains("###destination-create") && r.1 == "Name").unwrap();
                assert!((actual[1] - expected[1]).abs() <= 1.0);
                assert!(!app.edits.new_tag.as_ref().unwrap().destination.name.is_empty());
                let issues: Vec<_> = crate::layout_check::check(&h.scene.items, &h.scene.windows, size)
                    .into_iter().chain(crate::layout_check::check_items(&h.scene.items, &h.scene.windows))
                    .filter(|f| f.window.contains("###destination-create")).collect();
                assert!(issues.is_empty(), "{palette:?} {width}: {issues:?}");
                h.step(&mut app, &click("###package-create-cancel")).unwrap();
                assert_eq!(app.edits.new_tag.as_ref().unwrap().path, before);
                assert!(app.local_packages().is_empty());
            }
        }
    }

    /// New screen tag keeps its folder: the first key starts the name
    /// after it, and until there is one the dialog asks for it.
    #[test]
    fn a_new_screen_tag_types_its_name_after_the_folder() {
        let wgit = map::FourCC(*b"wgit");
        assert_eq!(new_tag_path("ui\\screens\\", wgit), Err("Enter a name after ui\\screens\\.".to_owned()));
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 900.0], 1.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("new-screen-caret");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.open_new_tag(NewTagScope::Screens, NewTagContext::default());
        h.capture(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Type("Test".into())).unwrap();
        let draft = app.edits.new_tag.as_ref().expect("New tag is open");
        assert_eq!(draft.path, "ui\\screens\\Test");
        assert!(!draft.caret_end, "the caret moved once");
    }
}
