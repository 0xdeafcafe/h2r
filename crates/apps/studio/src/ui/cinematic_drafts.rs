//! Draft a cutscene and inspect its cues before compiling it into a scenario.
//! The cue in hand is written before Compile, another cue or another draft
//! (`App::cinematic_cue_apply`), and Compile is offered once the open map
//! takes the draft (`App::cinematic_draft_fit`), else why not, up front.

use dear_imgui_rs::Ui;

use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::tips;

pub(super) fn draw(ui: &Ui, app: &mut App, _actions: &mut Vec<Action>) {
    if tips::told(ui, super::controls::action(ui, "New draft", "create-cinematic-draft"), "Starts an empty cutscene script, kept here until it goes into a map") {
        app.new_cinematic_draft();
    }
    ui.same_line();
    let mut open = None;
    if let Some(_menu) = super::controls::menu(
        ui,
        "Open draft",
        "open-cinematic-draft",
        "Saved cinematic drafts",
    ) {
        match crate::app::cinematic_drafts::saved(&app.data_root()) {
            Ok(drafts) if drafts.is_empty() => ui.text_disabled("No saved drafts"),
            Ok(drafts) => {
                for draft in drafts {
                    if theme::MenuEntry::new(&format!("{}###draft-{}", draft.title, draft.id)).show(ui) {
                        open = Some(draft);
                    }
                }
            }
            Err(why) => ui.text_wrapped(crate::plain::said(&why.to_string())),
        }
    }
    if let Some(draft) = open {
        // A cue that cannot be written keeps this draft open, with why.
        let _ = app.cinematic_draft_switch(draft);
    }
    let scenario = app.session.map_name().map(str::to_owned);
    let Some(id) = app.cinematic_drafts.active.as_ref().map(|d| d.id) else {
        said(ui, app);
        return;
    };
    ui.spacing();
    let mut title_changed = false;
    if let Some(draft) = app.cinematic_drafts.active.as_mut() {
        ui.set_next_item_width(-1.0);
        title_changed = tips::told(ui, ui.input_text("##cinematic-draft-title", &mut draft.title).build(), "Title: what the draft is called in the list");
    }
    theme::section(ui, "Timeline");
    let source = app.cinematic_drafts.active.as_ref().map(|d| d.source.clone()).unwrap_or_default();
    let mut pick = None;
    match hs::cinematic::timeline(&source, &format!("shot_{id}"), &|_| false) {
        Ok(timeline) => {
            for event in timeline.events {
                let (start, _) = event.span;
                let label = format!(
                    "{}   {} {}###cue-{start}",
                    crate::app::cinematics::timeline::timecode(event.tick),
                    event.call,
                    event.args.join(" ")
                );
                if tips::told(ui, ui.selectable_config(label).build(), "Script call: puts this line in the field below to edit, with its time in the scene") {
                    pick = Some(event.span);
                }
            }
        }
        Err(why) => ui.text_wrapped(crate::plain::shown(&why)),
    }
    if let Some(span) = pick {
        let _ = app.cinematic_cue_pick(span);
    }
    let mut apply = false;
    if let Some(cue) = app.cinematic_drafts.cue.as_mut().filter(|c| c.draft == id) {
        ui.set_next_item_width(-1.0);
        tips::told(ui, ui.input_text("##cinematic-cue", &mut cue.text).hint("Cue source").build(), "Cue: the script of the line picked above");
        apply = tips::told(ui, super::controls::action(ui, "Update cue", "update-cinematic-cue"), "Writes this line back into the draft's script");
        if cue.edited() {
            ui.text_disabled("Compile, another cue or another draft writes this cue first");
        }
    }
    if apply {
        let _ = app.cinematic_cue_apply();
    }
    let mut source_changed = false;
    if theme::fold(ui, "Cinematic source", false)
        && let Some(draft) = app.cinematic_drafts.active.as_mut()
    {
        source_changed = tips::told(ui, ui.input_text_multiline("##cinematic-draft-source", &mut draft.source, [-1.0, 160.0]).build(), "Script: the whole cutscene, in the game's script language");
    }
    // A cue nobody typed in follows the source; a typed one is kept, and
    // its write says so if the source moved under it.
    if source_changed && app.cinematic_drafts.cue.as_ref().is_some_and(|c| !c.edited()) {
        app.cinematic_drafts.cue = None;
    }
    if title_changed || source_changed {
        app.save_cinematic_draft();
    }
    if let Some(map) = scenario {
        let fit = app.cinematic_draft_fit();
        let off = fit.as_ref().err().map(String::as_str);
        if tips::told(ui, super::controls::action_off(ui, &format!("Compile into {map}"), "install-cinematic-draft", off), "Compiles the script and adds it to the open map, as an edit to save") {
            let _ = app.cinematic_draft_compile();
        }
        if let Err(why) = &fit {
            ui.text_colored(theme::WARN, crate::plain::shown(why));
        }
    } else {
        ui.text_disabled(
            "Open a scenario when you’re ready to compile the draft and preview it in the map.",
        );
    }
    said(ui, app);
}

/// The last cue write's or compile's line, and why the file did not save.
fn said(ui: &Ui, app: &App) {
    match &app.cinematic_drafts.said {
        Some(Ok(line)) => ui.text_disabled(line),
        Some(Err(why)) => ui.text_colored(theme::WARN, crate::plain::shown(why)),
        None => {}
    }
    if let Some(why) = &app.cinematic_drafts.issue {
        super::states::failed(ui, "Couldn’t save cinematic draft", why);
    }
}
