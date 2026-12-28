//! The code of a disc shader (docs/apps/studio/design/material.md, "Code"):
//! each pass's vertex and pixel programs as the renderer is given them, and
//! an **Override** a pass, the linked WGSL edited, checked, pushed to the
//! paired game and taken away again. The Material screen draws it in its
//! Code pane; the material itself is `ui::screens::material`.

use crate::ui::kit::words;
use std::collections::HashMap;

use dear_imgui_rs::InputTextMultilineFlags;
use dear_imgui_rs::Ui;
use map::TagId;
use scenario_edit::native_view::code::{PassCode, ProgramCode};

#[cfg(feature = "native")]
pub(super) use super::fx::show_fields as placeholder;
use crate::App;
use crate::app::shader::ShaderRead;
use crate::app::Action;
#[cfg(feature = "native")]
use crate::app::shader_override as ovr;
use crate::theme::{self, icon};
#[cfg(feature = "native")]
use crate::ui::kit::button::{Button, Tone};
#[cfg(feature = "native")]
use crate::ui::kit::{dialog, feedback, menu};

/// What the passes read so far are of.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    tag: TagId,
    rev: u64,
    map: Option<String>,
}

#[derive(Default)]
pub(crate) struct CodeUi {
    /// The passes read so far, by pass number (implementation 0), for one
    /// document revision.
    code: Option<(Key, HashMap<usize, Result<PassCode, String>>)>,
    /// The game's program id typed into the Override box (16 hex digits).
    #[cfg(feature = "native")]
    program: String,
}

/// What the code is, over the passes.
#[cfg(feature = "native")]
const ABOUT: &str = "What the renderer is given. The listings are read only and nothing here is written into the map; an Override edits the linked program for the game's renderer.";
#[cfg(not(feature = "native"))]
const ABOUT: &str = "What the renderer is given, to read. Not in the browser: an Override, which is sent to a running game.";

/// A node for each pass, read when it is opened.
#[cfg_attr(not(feature = "native"), allow(unused_variables))]
pub(crate) fn code(ui: &Ui, app: &App, read: &ShaderRead, st: &mut CodeUi, actions: &mut Vec<Action>) {
    let total: usize = read.passes.values().sum();
    if total == 0 {
        words::muted(ui, "No pass of this material was read.");
        return;
    }
    let key = Key { tag: read.tag, rev: app.shown_tags().rev(), map: app.shown_map_name().map(str::to_owned) };
    words::muted(ui, ABOUT);
    if st.code.as_ref().is_none_or(|(k, _)| *k != key) {
        st.code = Some((key, HashMap::new()));
    }
    let layers: Vec<usize> = read
        .passes
        .iter()
        .flat_map(|(&l, &n)| std::iter::repeat_n(l, n))
        .collect();
    for (pass, layer) in layers.into_iter().enumerate() {
        let Some(_node) = crate::ui::kit::disclosure::tree_node(ui, &format!("shader-code-{pass}"), &format!("Pass {pass} in layer {layer}"), dear_imgui_rs::TreeNodeFlags::empty())
        else {
            continue;
        };
        let Some((_, cache)) = st.code.as_mut() else {
            continue;
        };
        let code = cache
            .entry(pass)
            .or_insert_with(|| app.shader_code(read.tag, pass, 0));
        match code {
            Err(e) => words::warning(ui, format!("{} {e}", icon::ALERT)),
            Ok(c) => {
                if c.implementations > 1 {
                    words::muted(ui, format!(
                        "Implementation 0 of {}; `shader.code` reads the others.",
                        c.implementations
                    ));
                }
                program(ui, &format!("{pass}-vertex"), "Vertex program", &c.vertex);
                program(ui, &format!("{pass}-pixel"), "Pixel program", &c.pixel);
                #[cfg(feature = "native")]
                {
                    let ok = OverrideKey {
                        key: ovr::Key { tag: read.tag, pass, implementation: 0 },
                        linked: &c.linked,
                    };
                    override_box(ui, app, &ok, &mut st.program, actions);
                }
            }
        }
    }
}

/// The pass an override box is for and the text it starts from.
#[cfg(feature = "native")]
struct OverrideKey<'a> {
    key: ovr::Key,
    linked: &'a Result<String, String>,
}

/// The **Override** node of a pass: the linked program as editable text,
/// its check under it, and Push, Revert and Discard. The override changes
/// the game's renderer only; the map is not touched.
#[cfg(feature = "native")]
fn override_box(
    ui: &Ui,
    app: &App,
    o: &OverrideKey<'_>,
    program: &mut String,
    actions: &mut Vec<Action>,
) {
    let id = format!("shader-override-{}", o.key.pass);
    let Some(_node) = crate::ui::kit::disclosure::tree_node(ui, &id, "Override (WGSL)", dear_imgui_rs::TreeNodeFlags::empty()) else {
        return;
    };
    crate::ui::kit::words::note(ui, "Push writes a renderer override for the paired game. The map stays unchanged.", None);
    let draft = app.shader_overrides.draft(&o.key);
    let Some(start) = draft.or(o.linked.as_deref().ok()) else {
        if let Err(why) = o.linked {
            words::warning(ui, format!("{} {why}", icon::ALERT));
        }
        return;
    };
    let mut text = start.to_owned();
    let lines = text.lines().count().clamp(4, 24) as f32;
    crate::ui::kit::field::area_flags(ui, &format!("{id}-text"), crate::ui::kit::tips::Tip::new("Shader", "The program the paired game draws this with, to change here"), &mut text, [-1.0, lines * ui.text_line_height_with_spacing()], InputTextMultilineFlags::ALLOW_TAB_INPUT);
    if text != start {
        actions.push(Action::ShaderOverride(ovr::OverrideAction::Edit(o.key, text.clone())));
    }
    let checked = ovr::check(&text);
    if let Err(e) = &checked {
        crate::ui::kit::words::note(ui, &ovr::describe(e), Some(theme::WARN));
    }
    words::body(ui, "Game program");
    crate::ui::kit::field::TextField::new(&format!("{id}-program"), crate::ui::kit::tips::Tip::new("Game program", "Which of the game's own programs this one replaces, as 16 hex digits"), "16 hex digits from render.programs", ui.content_region_avail()[0].max(1.0)).show(ui, program);
    let parsed = ovr::parse_program(program.trim());
    let edited = draft.is_some() || text != start;
    let paired = app.pairing.link.as_ref().is_some_and(|link| link.paired);
    let pushed = app.shader_overrides.pushed_for(&o.key);
    let conflict = parsed.and_then(|p| app.shader_overrides.pushed(p)).is_some_and(|other| other.key != o.key);
    let push_off = push_reason(edited, checked.is_ok(), parsed.is_some(), conflict, paired);
    let revert_off = if pushed.is_empty() {
        Some("No override has been pushed from this pass")
    } else if pushed.iter().all(|(_, item)| item.state == ovr::State::Reverting) {
        Some("Waiting for the game to remove the override")
    } else {
        (!paired).then_some("Connect to the game to remove the override")
    };
    if let Some(why) = push_off && checked.is_ok() {
        crate::ui::kit::words::note(ui, why, None);
    }
    let confirm = format!("Discard shader edits?###discard-{}-{}", o.key.tag.0, o.key.pass);
    crate::ui::kit::bar::action_group(ui, |row| {
        let push_id = format!("{id}-push");
        let push = Button::new(&push_id, "Push", "Sends this WGSL to the connected game, in place of the pass's own").tone(Tone::Primary).off(push_off);
        if row.item(push.natural(ui), |ui| push.show(ui))
            && let Some(p) = parsed
        {
            actions.push(Action::ShaderOverride(ovr::OverrideAction::Push(o.key, p)));
        }
        let revert_id = format!("{id}-revert");
        let revert = Button::new(&revert_id, "Revert", "Gives the game the pass's own code back").off(revert_off);
        if row.item(revert.natural(ui), |ui| revert.show(ui)) {
            actions.push(Action::ShaderOverride(ovr::OverrideAction::Revert(o.key)));
        }
        let discard_id = format!("{id}-discard");
        let discard = Button::new(&discard_id, "Discard edits…", "Throws the draft away, once you say so").off((!edited).then_some("No draft to discard"));
        if row.item(discard.natural(ui), |ui| discard.show(ui)) {
            ui.open_popup(&confirm);
        }
    });
    discard_draft(ui, &confirm, o.key, actions);
    for (p, pushed) in pushed {
        let line = format!("{}: {}", ovr::program_text(p), pushed.state.id());
        match pushed.state.why() {
            Some(why) => words::warning(ui, format!("{} {line} ({why})", icon::ALERT)),
            None => words::muted(ui, line),
        }
    }
}

/// Only an explicit press of Discard removes a draft. The game keeps
/// the last program it received until Revert is used.
#[cfg(feature = "native")]
fn discard_draft(ui: &Ui, id: &str, key: ovr::Key, actions: &mut Vec<Action>) {
    use menu::Foot;

    let mut open = true;
    let Some(_modal) = dialog::auto_dialog(ui, id, Some(&mut open)) else { return };
    let width = dialog::dialog_width(ui, 376.0);
    let what = format!("The draft for pass {} will be lost. Any override already sent to the game will stay there.", key.pass);
    feedback::explain(ui, feedback::Level::Warning, &what, width);
    menu::rule(ui);
    let discard = Button::new("shader-discard-ok", "Discard draft", "Removes the unsaved code for this pass").tone(Tone::Danger);
    let cancel = Button::new("shader-discard-cancel", "Cancel", "Keeps the draft");
    let buttons = [(Foot::Does, discard), (Foot::Leaves, cancel)];
    if let Some(answer) = menu::dialog_foot_buttons(ui, &buttons, None, Some(Foot::Leaves)) {
        if answer == Foot::Does {
            actions.push(Action::ShaderOverride(ovr::OverrideAction::Discard(key)));
        }
        ui.close_current_popup();
    }
}

#[cfg(feature = "native")]
fn push_reason(edited: bool, valid: bool, program: bool, conflict: bool, paired: bool) -> Option<&'static str> {
    if !edited {
        Some("Edit the WGSL to create a draft")
    } else if !valid {
        Some("Fix the WGSL error before pushing")
    } else if !program {
        Some("Enter a program ID with 16 hexadecimal digits")
    } else if conflict {
        Some("Revert the other pass’s override for this program first")
    } else {
        (!paired).then_some("Connect to a running game to push this draft")
    }
}

/// One program: its warnings, then its listing and its WGSL, each in
/// a read-only box.
fn program(ui: &Ui, id: &str, title: &str, p: &ProgramCode) {
    let Some(_node) = crate::ui::kit::disclosure::tree_node(ui, &format!("shader-program-{id}"), title, dear_imgui_rs::TreeNodeFlags::empty())
    else {
        return;
    };
    for w in &p.warnings {
        words::warning(ui, format!("{} {w}", icon::ALERT));
    }
    for (what, text) in [("Listing", &p.listing), ("WGSL", &p.wgsl)] {
        let Some(text) = text else {
            words::muted(ui, format!("{what}: none"));
            continue;
        };
        words::body(ui, what);
        let lines = text.lines().count().clamp(2, 16) as f32;
        // A copy each frame: the box is for reading and selecting, and
        // what is typed into it is dropped.
        let mut shown = text.clone();
        crate::ui::kit::field::area_flags(ui, &format!("shader-{id}-{what}"), crate::ui::kit::tips::Tip::new(what, "The program as text, to read and copy"), &mut shown, [-1.0, lines * ui.text_line_height_with_spacing()], InputTextMultilineFlags::READ_ONLY);
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn only_discard_removes_the_draft_and_closes_the_question() {
        use crate::headless::{Headless, ONE_CONTEXT};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 420.0], 1.0) else { return };
        let key = ovr::Key { tag: TagId(42), pass: 2, implementation: 0 };
        let mut app = App::new();
        app.run_shader_override(ovr::OverrideAction::Edit(key, "draft".into()));
        let mut draw = |h: &mut Headless, ask: bool| {
            let mut actions = Vec::new();
            h.draw(|ui| {
                ui.window("Material").build(|| {
                    let id = "Discard shader edits?###test-discard";
                    if ask {
                        ui.open_popup(id);
                    }
                    discard_draft(ui, id, key, &mut actions);
                });
            }).unwrap();
            for action in actions {
                app.dispatch(action);
            }
            app.shader_overrides.draft(&key).is_some()
        };
        for (button, kept) in [("###shader-discard-cancel", true), ("###shader-discard-ok", false)] {
            assert!(draw(&mut h, true));
            assert!(draw(&mut h, false));
            assert!(draw(&mut h, false));
            let at = h.scene.find(button).unwrap().1;
            for down in [false, true, false] {
                h.mouse(at, down);
                draw(&mut h, false);
            }
            assert_eq!(draw(&mut h, false), kept);
            assert!(h.scene.find(button).is_err());
        }
    }

    #[test]
    fn shader_push_needs_a_valid_draft_program_and_link() {
        assert!(push_reason(false, true, true, false, true).unwrap().contains("draft"));
        assert!(push_reason(true, false, true, false, true).unwrap().contains("WGSL"));
        assert!(push_reason(true, true, false, false, true).unwrap().contains("16"));
        assert!(push_reason(true, true, true, true, true).unwrap().contains("Revert"));
        assert!(push_reason(true, true, true, false, false).unwrap().contains("Connect"));
        assert_eq!(push_reason(true, true, true, false, true), None);
    }
}
