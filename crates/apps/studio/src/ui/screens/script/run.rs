//! Running the script shown, and going past the stops in it
//! (docs/apps/studio/design/scripts.md, "While the level runs").

use agent_proto::hs::{StepHow, SwapThreads};
use dear_imgui_rs::{FocusedFlags, Key, Ui};

use super::shown;
use crate::app::script_swap::{Went, When};
use crate::app::{Action, App, ScriptAction};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const WHEN: [&str; 2] = ["On save", "As I type"];
const WHEN_DOES: [&str; 2] = [
    "Compiling a script into the level puts it in the running level too",
    "What you type goes in when you pause and it compiles. Nothing is saved",
];

/// A step: its control, its key as the table of keys says it, and what it does.
const STEPS: [(StepHow, &str, &str, &str, &str); 4] = [
    (StepHow::On, "script-carry-on", "Carry on", "Let the held script carry on, or play", "Lets the held script and the game go on"),
    (StepHow::Over, "script-step", "Step", "Step to the next call", "Runs this call and holds at the next one"),
    (StepHow::In, "script-step-in", "Step in", "Step into the script it calls", "Goes into the script this call runs, and holds there"),
    (StepHow::Out, "script-step-out", "Step out", "Step out to the script that called it", "Runs to the end of this script and holds where it was called"),
];

/// Whether the level's own test is running: what goes by it shows then.
pub(super) fn plays(app: &App) -> bool {
    app.can_apply_script_to_test().is_ok()
}

pub(super) fn run_button() -> Button<'static> {
    Button::new("script-run", "Run this script", "Starts the script from its top in the running level, as it is typed").icon(Icon::Play)
}

/// Why the script shown can not be run.
pub(super) fn run_off(app: &App) -> Option<&'static str> {
    match shown(app, |_, e, _| matches!(e.source.item, hs::Item::Script(_))) {
        None => Some("Pick a script first"),
        Some(false) => Some("A global holds a value. Only a script runs"),
        Some(true) => app.can_apply_script_to_test().err(),
    }
}

pub(super) fn run(app: &mut App) {
    if let Err(why) = app.script_run() {
        app.error(format!("Not run: {}", why.line()));
    }
}

fn step(app: &mut App, how: StepHow) {
    if let Err(why) = app.script_step_held(how) {
        app.info(why.to_owned());
    }
}

/// The four steps, on a bar.
pub(super) fn steps(ui: &Ui, app: &mut App) {
    let off = app.can_step_script().err();
    for (n, (how, id, words, key, does)) in STEPS.into_iter().enumerate() {
        if n > 0 {
            bar::next(ui);
        }
        let tone = if how == StepHow::On && off.is_none() { Tone::Primary } else { Tone::Plain };
        if Button::new(id, words, does).tone(tone).key(Bound::Panel(key)).off(off).show(ui) {
            step(app, how);
        }
    }
}

/// Their keys, wherever on the page the keyboard is.
pub(super) fn keys(ui: &Ui, app: &mut App) {
    let io = ui.io();
    if io.key_super() || io.key_ctrl() || io.key_alt() || !ui.is_window_focused_with_flags(FocusedFlags::ROOT_AND_CHILD_WINDOWS) {
        return;
    }
    let how = match io.key_shift() {
        true if ui.is_key_pressed_with_repeat(Key::F11, false) => StepHow::Out,
        // With nothing held F5 is Play, which the window runs.
        false if app.can_step_script().is_ok() && ui.is_key_pressed_with_repeat(Key::F5, false) => StepHow::On,
        false if ui.is_key_pressed(Key::F10) => StepHow::Over,
        false if ui.is_key_pressed(Key::F11) => StepHow::In,
        _ => return,
    };
    step(app, how);
}

/// What came of the last change, or of a stop: how it stands and the words.
pub(super) fn line(app: &App) -> Option<(Level, String)> {
    let swap = &app.scripts.swap;
    if let Some(why) = shown(app, |_, e, _| e.source.name.clone()).and_then(|name| app.scripts.debug.refusal(&name)) {
        return Some((Level::Warning, format!("The stop is not in the game: {why}")));
    }
    if swap.waits {
        return Some((Level::Info, "Goes in when it compiles".to_owned()));
    }
    let words = swap.line()?;
    Some((match swap.went {
        Went::Refused(_) => Level::Error,
        Went::Sending | Went::Idle => Level::Info,
        Went::Done(_) => Level::Done,
    }, words))
}

/// **Update the game** and when it happens by itself, on the strip under the
/// text.
pub(super) fn updates(ui: &Ui, cx_app: &mut App, actions: &mut Vec<Action>) {
    let picked = shown(cx_app, |_, _, _| ()).is_none().then_some("Pick a script first");
    let off = picked.or(cx_app.can_apply_script_to_test().err());
    let go = Button::new("script-swap", "Update the game", "Puts the script in the running level as it is typed. The level is not loaded again");
    if go.beside_field().off(off).show(ui) && let Some(source) = shown(cx_app, |_, _, d| d.text.clone()) {
        actions.push(Action::Script(ScriptAction::PutInGame { source }));
    }
    bar::gap(ui);
    let swap = &mut cx_app.scripts.swap;
    let when = match swap.when {
        When::OnSave => 0,
        When::AsTyped => 1,
        // Turned off over the agent API.
        When::Asked => WHEN.len(),
    };
    if let Some(n) = bar::centred(ui, size::FIELD, || tabs::segmented_tips(ui, &WHEN, &WHEN_DOES, "script-swap-when", when)) {
        swap.when = if n == 1 { When::AsTyped } else { When::OnSave };
    }
}

/// How wide [`updates`] is.
pub(super) fn updates_width(ui: &Ui) -> f32 {
    let go = Button::new("script-swap", "Update the game", "").natural(ui);
    let when: f32 = WHEN.iter().map(|w| ui.calc_text_size(w)[0] + 2.0 * size::ICON).sum();
    go + bar::gap_width() + when
}

/// What a script that is running does with its new text, in the page's menu.
pub(super) fn threads_row(ui: &Ui, cx: &mut Cx<'_, '_>) {
    let swap = &mut cx.app.scripts.swap;
    let finish = swap.threads == SwapThreads::Finish;
    let does = "A script that is running ends its old text first, and the new one runs the next time. Otherwise it starts again";
    if MenuRow::new("script-swap-finish", "Let a running script finish first").does(does).check(finish).show(ui) {
        swap.threads = if finish { SwapThreads::StartAgain } else { SwapThreads::Finish };
    }
}
