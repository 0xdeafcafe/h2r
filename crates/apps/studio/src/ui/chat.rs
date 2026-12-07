//! The Chat panel in the bottom dock of every scope
//! (docs/apps/studio/guide/editor-guide-content.md, "Chatting with Studio"): a model
//! that drives Studio through its own agent API (`ai::session`,
//! `api/chat.rs`).
//!
//! Down the panel the history: what the owner said, what the model
//! answered as it streams in, and each tool call as one collapsed row (the
//! method, its state; opened: the arguments and the result). A failed
//! call says what failed on a line of its own, and the pictures a call's
//! result names (a `view.snapshot`) show under it. A call that
//! writes files, exports, or starts or pairs a game asks first in an
//! approval row with **Allow** and **Deny**, unless **Auto** is on. Under
//! it the input: Enter sends, Shift+Enter adds a line. The panel only
//! leaves requests on [`App::chat`]; the driver (`Api::step_chat`) runs
//! them between frames, so a call is one the agent API runs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use dear_imgui_rs::{InputTextMultilineFlags, Ui};

use crate::app::App;
use crate::app::map_pack::Picture;
use crate::ai::session::{CallRow, CallState, Entry};
use crate::theme::{self, icon};
use crate::ui::map_list::MapListUi;
use crate::ui::states;
use crate::viewport::Gpu;

/// How tall a call's pictures are drawn, in points.
const PICTURE_HEIGHT: f32 = 140.0;

/// The longest arguments shown beside a collapsed call, in characters.
const ARGS_PREVIEW: usize = 60;

/// How many lines tall the input is.
const INPUT_LINES: f32 = 3.0;

/// The panel's UI-only state.
#[derive(Default)]
pub struct ChatUi {
    /// What is typed.
    pub input: String,
    /// Take the keyboard again next frame (after a send or a new line).
    refocus: bool,
    /// How much the history had last frame: entries and streamed bytes.
    seen: (usize, usize),
    /// The pictures read from disk, by path (`None`: it does not read).
    pictures: HashMap<PathBuf, Option<Arc<Picture>>>,
    /// The pictures on the GPU, keyed `chat/<path>`.
    textures: MapListUi,
}

fn cut(s: &str, max: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let mut out: String = one.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

fn tone(state: CallState) -> ([f32; 4], &'static str) {
    match state {
        CallState::Waiting => (theme::WARN, icon::EYE),
        CallState::Done => (theme::OK, icon::CHECK),
        CallState::Failed => (theme::ERROR, icon::ALERT),
        CallState::Denied => (theme::DIM, icon::CLOSE),
    }
}

/// Draw the panel.
pub fn draw(ui: &Ui, app: &mut App, st: &mut ChatUi, gpu: &mut Gpu<'_>) {
    header(ui, app, st, gpu);
    ui.separator();
    let input_height = ui.text_line_height_with_spacing() * INPUT_LINES + 8.0;
    let reserve = input_height + ui.frame_height_with_spacing() + 12.0;
    theme::panel_body_above(ui, "##chat-lines", reserve, || lines(ui, app, st, gpu));
    input(ui, app, st, input_height);
}

/// The strip: the Auto switch, the model, and Stop or New chat.
fn header(ui: &Ui, app: &mut App, st: &mut ChatUi, gpu: &mut Gpu<'_>) {
    crate::theme::checkbox(ui, "Auto##chat-auto", &mut app.chat.auto);
    ui.set_item_tooltip("Run every call without asking, including ones that write files or start a game");
    let model = if app.chat.model.is_empty() {
        app.ai
            .chat_provider(&app.chat.provider)
            .map(|p| p.default_model().to_owned())
            .unwrap_or_default()
    } else {
        app.chat.model.clone()
    };
    ui.same_line();
    ui.text_disabled(format!("{}, {model}", app.chat.provider));
    let u = app.chat.usage;
    if u.prompt_tokens + u.completion_tokens > 0 {
        ui.same_line();
        ui.text_disabled(format!("{} tokens in, {} out", u.prompt_tokens, u.completion_tokens));
    }
    if app.chat.busy() {
        ui.same_line();
        if crate::theme::button(ui, &format!("{} Stop###chat-stop", icon::CLOSE), crate::theme::ButtonKind::Danger) {
            app.chat.stop_asked = true;
        }
        ui.set_item_tooltip("Stop the turn: the calls not run are denied");
    } else if !app.chat.entries.is_empty() {
        ui.same_line();
        if crate::ui::controls::ghost(ui, "New chat", "chat-new") && app.chat.clear() {
            // The old conversation's pictures go with it.
            st.pictures.clear();
            st.textures.forget(gpu, "chat/");
        }
        ui.set_item_tooltip("Forget this conversation");
    }
}

/// The history, the answer streaming in, the approval row and the error.
fn lines(ui: &Ui, app: &mut App, st: &mut ChatUi, gpu: &mut Gpu<'_>) {
    let at_bottom = ui.scroll_y() >= ui.scroll_max_y() - 1.0;
    {
        let c = &app.chat;
        if c.entries.is_empty() && !c.thinking() && c.error.is_none() {
            states::empty(
                ui,
                "Ask the model to do something in Studio: every call it makes is a Studio method, undoable and in the Log",
            );
        }
        for (i, entry) in c.entries.iter().enumerate() {
            match entry {
                Entry::User(text) => {
                    ui.text_colored(theme::ACCENT, "You");
                    ui.text_wrapped(text);
                }
                Entry::Assistant(text) => {
                    ui.text_colored(theme::DIM, "Model");
                    ui.text_wrapped(text);
                }
                Entry::Notice(text) => ui.text_disabled(text),
                Entry::Call(row) => {
                    call_row(ui, i, row);
                    pictures(ui, st, gpu, &row.images);
                }
            }
        }
        if c.thinking() {
            if c.live().is_empty() {
                states::loading_step(ui, "Waiting for the model");
            } else {
                ui.text_colored(theme::DIM, "Model");
                ui.text_wrapped(c.live());
            }
        }
    }
    if let Some(row) = app.chat.pending().cloned() {
        approval(ui, app, &row);
    }
    if let Some((what, why)) = &app.chat.error {
        states::failed(ui, what, why);
    }
    let now = (app.chat.entries.len(), app.chat.live().len());
    if at_bottom && now != st.seen {
        ui.set_scroll_here_y(1.0);
    }
    st.seen = now;
}

/// One tool call: collapsed to its method and state, opened to its
/// arguments and result.
fn call_row(ui: &Ui, i: usize, row: &CallRow) {
    let (colour, glyph) = tone(row.state);
    let _ = colour;
    let node = crate::theme::tree_node(ui, &format!("chat-call-{i}"), &format!("{glyph}  {}", row.method), dear_imgui_rs::TreeNodeFlags::empty());
    ui.same_line();
    ui.text_disabled(cut(&row.args, ARGS_PREVIEW));
    // A failed step says so plainly, without opening the row.
    if let Some(why) = row.failure() {
        ui.text_colored(theme::ERROR, icon::ALERT);
        ui.same_line();
        ui.text_wrapped(format!("{} failed: {}", row.method, cut(&why, 300)));
    }
    if let Some(_open) = node {
        ui.text_disabled("Arguments");
        ui.text_wrapped(if row.args.trim().is_empty() { "none" } else { row.args.as_str() });
        ui.text_disabled(match row.state {
            CallState::Waiting => "Waiting to run",
            CallState::Done => "Result",
            CallState::Failed => "Failed with",
            CallState::Denied => "Not run",
        });
        if let Some(result) = &row.result {
            ui.text_wrapped(result);
        }
    }
}

/// The pictures a call's result names, side by side as they fit (the
/// file in the tooltip); one that does not read says so.
fn pictures(ui: &Ui, st: &mut ChatUi, gpu: &mut Gpu<'_>, paths: &[PathBuf]) {
    let width = ui.content_region_avail()[0];
    let gap = ui.clone_style().item_spacing()[0];
    // How far along the line the pictures drawn so far reach.
    let mut used = 0.0;
    for path in paths {
        let pic = st
            .pictures
            .entry(path.clone())
            .or_insert_with(|| super::image_gen::picture(path))
            .clone();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(pic) = pic else {
            ui.text_colored(theme::ERROR, format!("{} {name} does not read", icon::ALERT));
            used = 0.0;
            continue;
        };
        let key = format!("chat/{}", path.display());
        let Some(tex) = st.textures.picture(gpu, &key, &pic) else {
            continue;
        };
        let scale = PICTURE_HEIGHT / pic.height.max(1) as f32;
        let size = [pic.width as f32 * scale, PICTURE_HEIGHT];
        if used > 0.0 && used + gap + size[0] <= width {
            ui.same_line();
            used += gap + size[0];
        } else {
            used = size[0];
        }
        ui.image(tex, size);
        ui.set_item_tooltip(format!("{name} \u{b7} {}", path.display()));
    }
}

/// The call that asks first, and the owner's answer.
fn approval(ui: &Ui, app: &mut App, row: &CallRow) {
    ui.separator();
    ui.text_colored(theme::WARN, format!("{} {} asks first", icon::ALERT, row.method));
    if let Some(why) = row.ask {
        ui.text_disabled(format!("It {why}."));
    }
    ui.text_wrapped(cut(&row.args, 300));
    if ui.button(format!("{} Allow##chat-allow", icon::CHECK)) {
        app.chat.decision = Some(true);
    }
    ui.same_line();
    if ui.button(format!("{} Deny##chat-deny", icon::CLOSE)) {
        app.chat.decision = Some(false);
    }
    ui.same_line();
    ui.text_disabled("Auto stops the asking");
}

/// The input: Enter sends, Shift+Enter adds a line.
fn input(ui: &Ui, app: &mut App, st: &mut ChatUi, height: f32) {
    if std::mem::take(&mut st.refocus) {
        ui.set_keyboard_focus_here();
    }
    let entered = ui
        .input_text_multiline("##chat-input", &mut st.input, [-1.0, height])
        .flags(
            InputTextMultilineFlags::ENTER_RETURNS_TRUE
                | InputTextMultilineFlags::CTRL_ENTER_FOR_NEW_LINE,
        )
        .build();
    let busy = app.chat.busy();
    let mut send = false;
    if entered {
        if ui.io().key_shift() {
            st.input.push('\n');
        } else {
            send = true;
        }
        st.refocus = true;
    }
    let empty = st.input.trim().is_empty();
    let off = ui.begin_disabled_with_cond(busy || empty);
    if ui.button(format!("{} Send##chat-send", icon::RUN)) {
        send = true;
    }
    off.end();
    ui.same_line();
    ui.text_disabled("Enter sends, Shift+Enter adds a line");
    if send && !busy && !empty {
        app.chat.outbox = Some(std::mem::take(&mut st.input));
    }
}
