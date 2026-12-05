//! Draft a cutscene and inspect its cues before compiling it into a scenario.

use dear_imgui_rs::Ui;

use crate::app::{Action, App, ScriptAction};
use crate::theme;

pub(super) fn draw(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if super::controls::action(ui, "New cinematic", "create-cinematic-draft") {
        actions.push(Action::OpenCinematicDrafts { create: true });
    }
    ui.same_line();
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
                    if ui.menu_item(format!("{}###draft-{}", draft.title, draft.id)) {
                        app.cinematic_drafts.active = Some(draft);
                        app.cinematic_drafts.cue = None;
                        app.cinematic_drafts.issue = None;
                    }
                }
            }
            Err(why) => ui.text_wrapped(why.to_string()),
        }
    }
    let scenario = app.session.map_name().map(str::to_owned);
    let Some(draft) = &mut app.cinematic_drafts.active else {
        return;
    };
    ui.spacing();
    ui.set_next_item_width(-1.0);
    let title_changed = ui
        .input_text("##cinematic-draft-title", &mut draft.title)
        .build();
    theme::section(ui, "Timeline");
    match hs::cinematic::timeline(&draft.source, &format!("shot_{}", draft.id), &|_| false) {
        Ok(timeline) => {
            for event in timeline.events {
                let (start, end) = event.span;
                if ui
                    .selectable_config(format!(
                        "{}   {} {}###cue-{start}",
                        super::cinematics::clock(event.tick),
                        event.call,
                        event.args.join(" ")
                    ))
                    .build()
                    && let Some(source) = draft.source.get(start..end)
                {
                    app.cinematic_drafts.cue = Some(crate::app::cinematic_drafts::CueEdit {
                        draft: draft.id,
                        span: event.span,
                        before: source.to_owned(),
                        text: source.to_owned(),
                    });
                }
            }
        }
        Err(why) => ui.text_wrapped(why),
    }
    let mut cue_changed = false;
    if let Some(cue) = &mut app.cinematic_drafts.cue {
        let (start, end) = cue.span;
        if cue.draft == draft.id && draft.source.get(start..end) == Some(cue.before.as_str()) {
            ui.set_next_item_width(-1.0);
            ui.input_text("##cinematic-cue", &mut cue.text)
                .hint("Cue source")
                .build();
            if super::controls::action(ui, "Update cue", "update-cinematic-cue") {
                draft.source.replace_range(start..end, cue.text.trim());
                cue_changed = true;
            }
        }
    }
    let source_changed = theme::fold(ui, "Cinematic source", false)
        && ui
            .input_text_multiline("##cinematic-draft-source", &mut draft.source, [-1.0, 160.0])
            .build();
    if source_changed || cue_changed {
        app.cinematic_drafts.cue = None;
    }
    if let Some(map) = scenario {
        if super::controls::action(
            ui,
            &format!("Compile into {map}"),
            "install-cinematic-draft",
        ) {
            actions.push(Action::Script(ScriptAction::Compile {
                source: draft.source.clone(),
                apply: true,
            }));
        }
        if let Some(crate::app::script_edit::Outcome::Failed(why)) = &app.scripts.compile {
            ui.text_wrapped(why.line());
        }
    } else {
        ui.text_disabled(
            "Open a scenario when you’re ready to compile the draft and preview it in the map.",
        );
    }
    if title_changed || source_changed || cue_changed {
        app.save_cinematic_draft();
    }
    if let Some(why) = &app.cinematic_drafts.issue {
        super::states::failed(ui, "Couldn’t save cinematic draft", why);
    }
}
