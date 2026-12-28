//! When a changed script goes into the running level, and what came of it:
//! the head of the In the game pane.

use agent_proto::hs::SwapThreads;

use super::shown;
use crate::app::script_swap::{Went, When};
use crate::app::{Action, ScriptAction};
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const WHEN: [&str; 2] = ["On save", "As I type"];
const WHEN_DOES: [&str; 2] = [
    "Compiling a script into the level puts it in the running level too",
    "What you type goes in when you pause and it compiles. Nothing is saved",
];
const THREADS: [&str; 2] = ["Start again", "Finish first"];

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let picked = shown(cx.app, |_, _, _| ()).is_none().then_some("Pick a script first");
    let off = picked.or(cx.app.can_apply_script_to_test().err());
    let mut put = false;
    let swap = &mut cx.app.scripts.swap;
    let width = ui.content_region_avail()[0];
    bar::pane_bar(ui, "script-swap-tools", width, 0.0, |end, w| {
        if end != bar::End::Left {
            return;
        }
        let go = Button::new("script-swap", "Update the game", "Puts the script in the running level as it is typed. The level is not loaded again");
        put = bar::centred(ui, size::FIELD, || go.icon(Icon::Play).beside_field().off(off).show(ui));
        bar::gap(ui);
        let when = match swap.when {
            When::OnSave => 0,
            When::AsTyped => 1,
            // Turned off over the agent API.
            When::Asked => WHEN.len(),
        };
        if let Some(n) = bar::centred(ui, size::FIELD, || tabs::segmented_tips(ui, &WHEN, &WHEN_DOES, "script-swap-when", when)) {
            swap.when = if n == 1 { When::AsTyped } else { When::OnSave };
        }
        bar::gap(ui);
        bar::word(ui, "If it is running");
        let on = usize::from(swap.threads == SwapThreads::Finish);
        let tip = Tip::new("If the script is running", "Start again runs the new text from its top. Finish first lets it end its old text, and the new one runs the next time");
        if let Some(n) = Combo::new("script-swap-threads", tip, THREADS[on], size::COMBO_MIN.min(w)).bar().choose(ui, &THREADS, on) {
            swap.threads = if n == 1 { SwapThreads::Finish } else { SwapThreads::StartAgain };
        }
    });
    if swap.waits {
        Row::new("script-swap-waits", "Goes in when it compiles").list().icon(Icon::Clock).does("Problems says what is wrong").show(ui);
    } else if let Some(line) = swap.line() {
        let (icon, does) = match swap.went {
            Went::Refused(_) => (Icon::Error, "Put in test loads the level again with it"),
            Went::Sending => (Icon::Clock, "The game takes it at its next tick"),
            _ => (Icon::Done, "What became of each script"),
        };
        Row::new("script-swap-went", &line).list().icon(icon).does(does).show(ui);
    }
    if put && let Some(source) = shown(cx.app, |_, _, d| d.text.clone()) {
        cx.actions.push(Action::Script(ScriptAction::PutInGame { source }));
    }
}
