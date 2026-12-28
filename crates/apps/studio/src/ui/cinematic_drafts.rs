//! Draft a cutscene and inspect its cues before compiling it into a scenario.
//! The cue in hand is written before Compile, another cue or another draft
//! (`App::cinematic_cue_apply`), and Compile is offered once the open map
//! takes the draft (`App::cinematic_draft_fit`), else why not, up front.

use crate::ui::kit::words;
use dear_imgui_rs::Ui;

use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips;

pub(super) fn draw(ui: &Ui, app: &mut App, _actions: &mut Vec<Action>) {
    if tips::told(ui, crate::ui::kit::button::action(ui, "New draft", "create-cinematic-draft"), "Starts an empty cutscene script, kept here until it goes into a map") {
        app.new_cinematic_draft();
    }
    crate::ui::kit::bar::same_line_if_fits(ui, "Open draft");
    let mut open = None;
    if let Some(_menu) = crate::ui::kit::menu::rich::menu(
        ui,
        "Open draft",
        "open-cinematic-draft",
        "Saved cinematic drafts",
    ) {
        match crate::app::cinematic_drafts::saved(&app.data_root()) {
            Ok(drafts) if drafts.is_empty() => words::muted(ui, "No saved drafts"),
            Ok(drafts) => {
                for draft in drafts {
                    if crate::ui::kit::menu::rich::MenuEntry::new(&format!("{}###draft-{}", draft.title, draft.id)).show(ui) {
                        open = Some(draft);
                    }
                }
            }
            Err(why) => words::wrapped(ui, crate::plain::said(&why.to_string())),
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
        let tip = crate::ui::kit::tips::Tip::new("Title", "What the draft is called in the list");
        title_changed = crate::ui::kit::field::TextField::new("cinematic-draft-title", tip, "", ui.content_region_avail()[0] - 1.0)
            .show(ui, &mut draft.title);
    }
    crate::ui::kit::words::section(ui, "Timeline");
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
                if Row::from_label(&label).list()
                    .does("Puts this script call in the field below to edit, with its time in the scene")
                    .show(ui).clicked
                {
                    pick = Some(event.span);
                }
            }
        }
        Err(why) => words::wrapped(ui, crate::plain::shown(&why)),
    }
    if let Some(span) = pick {
        let _ = app.cinematic_cue_pick(span);
    }
    let mut apply = false;
    if let Some(cue) = app.cinematic_drafts.cue.as_mut().filter(|c| c.draft == id) {
        let tip = crate::ui::kit::tips::Tip::new("Cue", "The script of the line picked above");
        crate::ui::kit::field::TextField::new("cinematic-cue", tip, "Cue source", ui.content_region_avail()[0] - 1.0)
            .show(ui, &mut cue.text);
        apply = tips::told(ui, crate::ui::kit::button::action(ui, "Update cue", "update-cinematic-cue"), "Writes this line back into the draft's script");
        if cue.edited() {
            words::muted(ui, "Compile, another cue or another draft writes this cue first");
        }
    }
    if apply {
        let _ = app.cinematic_cue_apply();
    }
    let mut source_changed = false;
    if crate::ui::kit::disclosure::fold(ui, "Cinematic source", false)
        && let Some(draft) = app.cinematic_drafts.active.as_mut()
    {
        let tip = crate::ui::kit::tips::Tip::new("Script", "The whole cutscene, in the game's script language");
        source_changed = crate::ui::kit::field::area(ui, "cinematic-draft-source", tip, &mut draft.source, [-1.0, 160.0]);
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
        if tips::told(ui, crate::ui::kit::button::action_off(ui, &format!("Compile into {map}"), "install-cinematic-draft", off), "Compiles the script and adds it to the open map, as an edit to save") {
            let _ = app.cinematic_draft_compile();
        }
        if let Err(why) = &fit {
            words::warning(ui, crate::plain::shown(why));
        }
    } else {
        words::muted(ui,
            "Open a scenario when you’re ready to compile the draft and preview it in the map.",
        );
    }
    said(ui, app);
}

/// The last cue write's or compile's line, and why the file did not save.
fn said(ui: &Ui, app: &App) {
    match &app.cinematic_drafts.said {
        Some(Ok(line)) => words::muted(ui, line),
        Some(Err(why)) => words::warning(ui, crate::plain::shown(why)),
        None => {}
    }
    if let Some(why) = &app.cinematic_drafts.issue {
        super::states::failed(ui, "Couldn’t save cinematic draft", why);
    }
}
