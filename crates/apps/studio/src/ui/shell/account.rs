//! ick's one Live account (docs/apps/studio/agent-api/agent-api.md, "Live
//! account"): who is signed in, Sign out, or the gamertag and the code that
//! sign in. Tools > Live account opens it, and so does any page that needs
//! an account ([`crate::app::live_account::LiveAccount::open_menu`]). A Live
//! admin also gets **Playlists**.

use dear_imgui_rs::{Key, Ui};

use crate::app::live_account::LiveAction;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::controls::popup_anchor;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch;

const LIST: &str = "##live-account";
const WIDTH: f32 = 240.0;

/// The account's popup, while it is open, with its upper right corner at
/// `at`.
pub(super) fn popup(ui: &Ui, app: &mut App, at: [f32; 2], actions: &mut Vec<Action>) {
    if std::mem::take(&mut app.live_account.open_menu) {
        let corner = popup_anchor::Rect { min: [at[0] - WIDTH, at[1]], max: at };
        popup_anchor::open_popup_from(ui, LIST, corner);
    }
    let Some(_open) = menu::popup(ui, LIST) else { return };
    let busy = app.live_account.busy().then_some("Live is busy with the last request");
    match app.shown_gamertag().map(str::to_owned) {
        Some(who) => {
            line(ui, t::TEXT, &format!("Signed in to Live as {who}"));
            // A Live admin's tool: no row for anyone else.
            if app.live_account.is_admin() {
                let on = app.page_key(app.front_page()) == "playlists";
                if MenuRow::new("live-playlists", "Playlists").does("The maps and game types Live serves").mark(on).show(ui) {
                    actions.push(Action::OpenPage("playlists".into()));
                }
            }
            if MenuRow::new("live-sign-out", "Sign out").does("Forgets this sign-in on this Mac").icon(Icon::Players).off(busy).show(ui) {
                actions.push(Action::Live(LiveAction::SignOut));
            }
        }
        None => {
            let name = Tip::new("Gamertag", "Your h2 Live gamertag");
            TextField::new("live-gamertag", name, "Gamertag", WIDTH).show(ui, &mut app.live_account.gamertag_draft);
            ui.dummy([1.0, space::ICON]);
            let code = Tip::new("Sign-in code", "The code Live gave you for this gamertag");
            TextField::new("live-code", code, "Sign-in code", WIDTH).secret().show(ui, &mut app.live_account.code_draft);
            ui.dummy([1.0, space::EDGE]);
            let go = Button::new("live-sign-in", "Sign in", "Signs in, so what you publish is yours").tone(Tone::Primary).off(busy).show(ui);
            let ready = busy.is_none() && !app.live_account.code_draft.is_empty();
            if go || (ready && ui.is_key_pressed(Key::Enter)) {
                actions.push(Action::Live(LiveAction::SignIn {
                    gamertag: app.live_account.gamertag_draft.clone(),
                    code: app.live_account.code_draft.clone(),
                }));
            }
        }
    }
    match &app.live_account.note {
        Some(Ok(words)) => line(ui, t::DIM, words),
        Some(Err(why)) => line(ui, theme::ERROR, &format!("Live did not take that: {why}")),
        None => {}
    }
}

/// A line of the popup.
fn line(ui: &Ui, ink: [f32; 4], words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = touch::text(ui, &theme::paint(), x + space::ICON, y, size::MENU_ROW, f32::MAX, ink, words);
    touch::tight(ui, || ui.dummy([w + 2.0 * space::ICON, size::MENU_ROW]));
}
