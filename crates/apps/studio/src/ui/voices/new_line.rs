//! **New line**, in a sound's **Lines** pane: a game character says a line
//! the disc does not have. The voice is picked in a list that shows each
//! one's state (not trained, training, ready), a voice that is not set up
//! shows its one-time setup as a progress line, the line is typed or
//! written by the Chat, **Generate** makes three takes to audition by
//! their waveform, and **Keep** adds one to the edit target package. All
//! the work is the app's ([`crate::app::new_line`]); the agent API's
//! `voice.newline.*` runs the same calls. docs/apps/studio/voice-cloning.md,
//! "New lines".
use dear_imgui_rs::Ui;

use super::{action, clock};
use crate::app::new_line::{Asked, Step, TAKES};
use crate::app::voice_batch::RowState;
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::voice;

/// The pane for the game sound `tag`.
pub(crate) fn pane(ui: &Ui, app: &mut App, tag: &str) {
    let id = app
        .voices
        .new_lines
        .drafts
        .iter()
        .rev()
        .find(|d| d.from_tag.as_deref() == Some(tag))
        .map(|d| d.id);
    let Some(id) = id else {
        if action(ui, "New line##sound-line-new", None) {
            let _ = app.new_line_start(Some(tag), None, "", "");
        }
        ui.same_line();
        ui.text_disabled("A line this character never said, in their voice");
        return;
    };
    let _id = ui.push_id(id as usize);
    voice_row(ui, app, id);
    let Some(d) = app.voices.new_lines.draft(id) else {
        return;
    };
    let ready = d.character.is_some();
    if !ready {
        return;
    }
    let voice = d.character.as_deref().and_then(|c| app.new_line_voice(c));
    let can_say = voice.as_ref().is_some_and(|v| v.dataset);

    // The scene and the line.
    ui.set_next_item_width(-1.0);
    if let Some(d) = app.voices.new_lines.draft_mut(id) {
        ui.input_text("##new-line-scene", &mut d.context)
            .hint("The scene: what is happening when this is said (for Write with Chat)")
            .build();
        ui.set_next_item_width(-1.0);
        ui.input_text_multiline("##new-line-text", &mut d.text, [-1.0, 48.0]).build();
    }
    let (text_empty, has_context, busy, asked, variants) = {
        let d = app.voices.new_lines.draft(id).expect("draft");
        (
            d.text.trim().is_empty(),
            !d.context.trim().is_empty(),
            d.busy(),
            d.asked(),
            d.variants.clone(),
        )
    };
    let write_off = if app.chat_session().is_none() {
        Some("The Chat has no session yet: open View > Chat first")
    } else if !has_context {
        Some("Say what is happening in the scene first")
    } else if asked == Some(Asked::Sending) {
        Some("The request is on its way")
    } else {
        None
    };
    if action(ui, &format!("{} Write with Chat##new-line-write", icon::SCROLL), write_off) {
        if let Err(e) = app.new_line_write(id, 5, None) {
            ui.text_colored(theme::WARN, e.to_string());
        }
    }
    ui.same_line();
    match &asked {
        Some(Asked::Sending) => ui.text_disabled("Asking the Chat..."),
        Some(Asked::Sent) if variants.is_empty() => {
            ui.text_disabled("The Chat has the scene: its lines appear here when it answers")
        }
        Some(Asked::Failed(w)) => ui.text_colored(theme::WARN, format!("{} {w}", icon::ALERT)),
        _ => {}
    }
    for (i, v) in variants.iter().enumerate() {
        let on = app.voices.new_lines.draft(id).is_some_and(|d| d.text == *v);
        if crate::ui::controls::option_row(ui, format!("{v}##variant-{i}"), on) {
            let _ = app.new_line_pick(id, i + 1);
        }
    }

    // Generate.
    let gen_off = if busy {
        Some("The takes are being made".to_owned())
    } else if text_empty {
        Some("Type the line, or write it with the Chat".to_owned())
    } else if !can_say {
        Some("Set the voice up first".to_owned())
    } else {
        None
    };
    if action(ui, &format!("{} Generate##new-line-generate", icon::SOUND), gen_off.as_deref())
        && let Err(e) = app.new_line_generate(id, None, TAKES)
    {
        ui.text_colored(theme::WARN, e.to_string());
    }
    takes(ui, app, id);
    let kept: Vec<_> = app
        .voices
        .new_lines
        .draft(id)
        .map(|d| d.kept.clone())
        .unwrap_or_default();
    for k in kept {
        ui.text_wrapped(format!("{} Kept {} in {}", icon::CHECK, k.tag, k.package));
    }
    if crate::theme::ButtonKind::Ghost.draw(ui, "Done##new-line-discard") {
        app.new_line_remove(id);
    }
    ui.separator();
}

/// The voice picker, and under it the voice's setup.
fn voice_row(ui: &Ui, app: &mut App, id: u64) {
    let current = app.voices.new_lines.draft(id).and_then(|d| d.character.clone());
    let voices = app.new_line_voices();
    let preview = match current.as_deref().and_then(|c| voices.iter().find(|v| v.id == c)) {
        Some(v) => format!("{}: {}", v.name, v.state),
        None => "Pick the character".to_owned(),
    };
    ui.text("Voice");
    ui.same_line();
    if let Some(_combo) = theme::combo(ui, "##new-line-voice", &preview, 260.0) {
        for v in &voices {
            let on = current.as_deref() == Some(v.id);
            if ui
                .selectable_config(format!("{}  ({})##voice-{}", v.name, v.state, v.id))
                .selected(on)
                .build()
            {
                let _ = app.new_line_set_character(id, v.id);
            }
            if ui.is_item_hovered() {
                ui.tooltip_text(&v.detail);
            }
        }
    }
    let Some(c) = current else {
        return;
    };
    let Some(v) = voices.iter().find(|v| v.id == c) else {
        return;
    };
    ui.same_line();
    ui.text_disabled(&v.detail);
    let setup = app.voices.new_lines.setup(&c).cloned();
    match setup.as_ref().map(|s| &s.step) {
        Some(Step::Failed(why)) => {
            ui.text_colored(
                theme::WARN,
                format!("{} Setup stopped: {}", icon::ALERT, voice::readable(why)),
            );
            if crate::theme::ButtonKind::Ghost.draw(ui, format!("Try again##new-line-setup-{c}")) {
                let _ = app.new_line_setup(&c, true, None);
            }
        }
        Some(s) if s.running() => {
            let line = app.setup_line(setup.as_ref().expect("setup"));
            crate::ui::states::spinner(ui);
            ui.same_line();
            ui.text_colored(theme::ACCENT, line);
            ui.same_line();
            if crate::theme::ButtonKind::Ghost.draw(ui, format!("Cancel##new-line-setup-cancel-{c}")) {
                app.new_line_setup_cancel(&c);
            }
            if ui.is_item_hovered() {
                ui.tooltip_text("Stops the setup before its next step; a step already running finishes on its own");
            }
        }
        _ if v.state == "not trained" => {
            if action(
                ui,
                &format!("Set up {} (one time, on this Mac)##new-line-setup-{c}", v.name),
                None,
            ) {
                let _ = app.new_line_setup(&c, true, None);
            }
            ui.same_line();
            ui.text_disabled("Builds the voice from your disc: nothing leaves the machine");
        }
        _ => {}
    }
}

/// The takes: state, waveform, Play and Keep.
fn takes(ui: &Ui, app: &mut App, id: u64) {
    let n = app.voices.new_lines.draft(id).map_or(0, |d| d.takes.len());
    for i in 0..n {
        let (take, state, said) = {
            let d = app.voices.new_lines.draft(id).expect("draft");
            let t = &d.takes[i];
            (t.n, t.state.clone(), t.said.clone())
        };
        let _id = ui.push_id(take as i32);
        ui.text(format!("Take {take}"));
        ui.same_line();
        match &state {
            RowState::Idle | RowState::Queued => ui.text_disabled("Waiting"),
            RowState::Running => ui.text_colored(theme::ACCENT, "The model is saying it"),
            RowState::Failed(w) => {
                ui.text_colored(theme::WARN, format!("{} {}", icon::ALERT, voice::readable(w)))
            }
            RowState::Done => {
                if let Some(s) = &said {
                    ui.text_colored(
                        theme::OK,
                        format!(
                            "{} {}  {:.1} LUFS",
                            icon::CHECK,
                            clock(s.levels.duration_ms),
                            s.levels.lufs
                        ),
                    );
                }
            }
        }
        if let Some(s) = said.filter(|_| state == RowState::Done) {
            wave(ui, &s);
            if action(ui, "Play##take-play", None) {
                let _ = app.new_line_play(id, take);
            }
            ui.same_line();
            if action(ui, "Keep##take-keep", None) {
                app.dispatch(Action::KeepNewLine { draft: id, take });
            }
            ui.same_line();
            if crate::theme::ButtonKind::Secondary.draw(ui, "Again##take-again") {
                let _ = app.new_line_retake(id, take);
            }
        }
    }
}

/// A take's waveform.
fn wave(ui: &Ui, said: &crate::app::announcer::Said) {
    let width = ui.content_region_avail()[0].max(64.0);
    let height = 40.0;
    let clip = crate::app::audition::Clip {
        rate: said.levels.rate,
        channels: 1,
        pcm: said.pcm.clone(),
    };
    let peaks = clip.peaks(width as usize);
    let origin = ui.cursor_screen_pos();
    ui.dummy([width, height]);
    let dl = ui.get_window_draw_list();
    dl.add_rect(origin, [origin[0] + width, origin[1] + height], theme::RAISED)
        .filled(true)
        .build();
    let mid = origin[1] + height * 0.5;
    for (i, [low, high]) in peaks.iter().enumerate() {
        let x = origin[0] + i as f32;
        let top = mid - f32::from(*high) / 32768.0 * height * 0.5;
        let bottom = mid - f32::from(*low) / 32768.0 * height * 0.5;
        dl.add_rect([x, top], [x + 1.0, bottom.max(top + 1.0)], theme::OK)
            .filled(true)
            .build();
    }
}
