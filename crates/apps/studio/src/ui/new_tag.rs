//! New tag (docs/apps/studio/new-asset.md, "New tag"): the one dialog every
//! entry point opens, prefilled from where it was opened
//! ([`crate::app::assets::NewTagContext`]). It creates a package-authored
//! tag and opens it through `App::go`.
use super::kit::button::{Button, Tone};
use super::kit::dialog::{Body, Dialog, Foot};
use crate::theme;
use crate::ui::kit::tips;
use dear_imgui_rs::Ui;

use crate::app::assets::{CopyRefusal, NewTagContext, NewTagDraft, NewTagScope, NewTagWritten, new_tag_path};
use crate::app::new_asset::keep_words;
use crate::app::{Action, App, kinds};

pub(super) const POPUP: &str = "New###create-tag";
const GROUP_POPUP: &str = "Tag type###create-tag-type";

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
    Dialog::new(POPUP).preview().show(ui, &mut shown, |d| {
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
                applies_to(ui, app, &mut draft);
                let mut choosing = ui.is_popup_open(GROUP_POPUP);
                d.form("Tag type", |_| {
                    if crate::ui::kit::button::picker(ui, &group_label(draft.group), "create-tag-group") {
                        draft.query.clear();
                        choosing = true;
                    }
                    tips::says(ui, "The kind of tag to create");
                });
                Dialog::new(GROUP_POPUP).lead("Choose the type of the new tag.").show(ui, &mut choosing, |list| {
                    let mut picked = None;
                    list.body(|| {
                        if list.search("create-tag-group-search", "Search the tag types", &mut draft.query) {
                            list.select(0);
                        }
                        let words: Vec<String> = draft.query.split_whitespace().map(str::to_lowercase).collect();
                        let mut groups: Vec<_> = draft.scope.groups().map(|g| (group_label(g), g)).collect();
                        groups.sort_by(|a, b| a.0.cmp(&b.0));
                        groups.retain(|(label, _)| words.iter().all(|w| label.to_lowercase().contains(w.as_str())));
                        let mut at = list.selection(groups.len());
                        list.list("##create-tag-groups", groups.len(), false, || {
                            for (i, (label, group)) in groups.iter().enumerate() {
                                let id = format!("{label}##g-{}", kinds::group_id(*group));
                                if list.pick(super::kit::row::Row::from_label(&id).does("Chooses this tag type"), at == i) {
                                    at = i;
                                }
                            }
                        });
                        list.select(at);
                        picked = groups.get(at).map(|p| p.1);
                        if picked.is_none() {
                            super::kit::words::muted(ui, "Nothing matches");
                        }
                    });
                    match list.action("create-tag-group", "Choose", false, picked.is_none().then_some("Choose a tag type")) {
                        Some(true) => {
                            if let Some(group) = picked {
                                draft.group = group;
                            }
                            true
                        }
                        hit => hit.is_some(),
                    }
                });
                d.form("Tag path", |width| {
                    let tip = tips::Tip::new("Tag path", "The folders and name of the new tag, with \\ between them");
                    super::kit::field::TextField::new("create-tag-path", tip, "Tag path", width).show_at_end(ui, &mut draft.path, &mut draft.caret_end);
                });
                let path = new_tag_path(&draft.path, draft.group);
                if let Err(why) = &path {
                    if draft.path.trim().is_empty() || draft.path.trim_end().ends_with(['\\', '/']) {
                        crate::ui::kit::words::note(ui, why, None);
                    } else {
                        d.error(why);
                    }
                }
                draft.destination.draw(ui, app, d.width(), &mut draft.package);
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
                    settle(&mut draft, asked.clone(), result);
                }
                let refusal = draft.checked.as_ref().and_then(|(_, why)| why.as_deref());
                reason = path.as_ref().err().map(String::as_str).or(blocked).or(refusal).map(str::to_owned);
                if let Some(why) = draft.failure.as_deref() {
                    crate::ui::states::failed(ui, "ick could not write the tag", why);
                    crate::ui::kit::words::note(ui, "Your inputs are kept. Retry checks again and creates it.", None);
                } else if let Some(why) = refusal {
                    crate::ui::kit::words::note(ui, why, Some(theme::ERROR));
                } else if let Some(reason) = blocked {
                    crate::ui::kit::words::note(ui, reason, None);
                } else if let Ok(path) = &path {
                    crate::ui::kit::words::note(ui, &format!("Creates {path}. It opens with its default values."), None);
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
fn applies_to(ui: &Ui, app: &App, draft: &mut NewTagDraft) {
    let choices = draft.scope.choices(app.loaded_map());
    if choices.len() < 2 {
        crate::ui::kit::words::note(ui, &format!("Applies to {}", draft.scope.label()), None);
        return;
    }
    crate::ui::kit::words::muted(ui, "Applies to");
    let labels: Vec<String> = choices.iter().map(NewTagScope::choice_label).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let at = choices.iter().position(|c| *c == draft.scope).unwrap_or(0);
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &labels, &["Which maps the tag is put in when the package is built"], "create-tag-scope", at)
    {
        // The next frame's check runs on the new scope before Create.
        draft.scope = choices[i].clone();
    }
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
