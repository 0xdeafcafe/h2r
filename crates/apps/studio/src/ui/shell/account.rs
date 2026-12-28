//! One Live account dialog for Tools, Share, Playlists and Forge.
//! The account keeps its request while the dialog is away.

use dear_imgui_rs::Ui;

use crate::app::live_account::LiveAction;
use crate::app::{Action, App};
use crate::ui::kit::button::Button;
use crate::ui::kit::dialog::{Dialog, Foot};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens as t;
use crate::ui::kit::words;

/// Keep the same modal ID while a sign-in or sign-out changes its contents.
pub(super) fn show(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let mut open = std::mem::take(&mut app.live_account.open_menu);
    let who = app.shown_gamertag().map(str::to_owned);
    let title = if who.is_some() { "Live account" } else { "Sign in to Live" };
    Dialog::new("###live-account").title(title).show(ui, &mut open, |d| {
        let busy = app.live_account.busy().then_some("Live is busy with the last request");
        if let Some(who) = who.as_ref() {
            d.body(|| {
                words::paragraph(ui, &format!("Signed in to Live as {who}"), t::TEXT, d.width());
                note(ui, app, d.width());
            });
            // Return should close the dialog, never sign out.
            let mut buttons = vec![
                (Foot::Other, Button::new("live-sign-out", "Sign out", "Forgets this sign-in on this computer").off(busy)),
            ];
            if app.live_account.is_admin() {
                buttons.push((Foot::Other, Button::new("live-playlists", "Playlists", "Opens the maps and game types Live serves").icon(Icon::Players)));
            }
            buttons.push((Foot::Does, Button::new("live-close", "Close", "Returns to your work")));
            match d.button_index(&buttons) {
                Some(0) => actions.push(Action::Live(LiveAction::SignOut)),
                Some(1) if app.live_account.is_admin() => actions.push(Action::OpenPage("playlists".into())),
                Some(_) => {}
                None => return false,
            }
            return true;
        }

        d.body(|| {
            let name = Tip::new("Gamertag", "Your h2 Live gamertag");
            let field = TextField::new("live-gamertag", name, "Gamertag", d.width()).off(busy);
            d.input_field("Gamertag", field, &mut app.live_account.gamertag_draft, None);
            let code = Tip::new("Sign-in code", "The six digits Live gave you for this gamertag");
            let field = TextField::new("live-code", code, "Six digits", d.width()).secret().off(busy);
            d.input_field("Sign-in code", field, &mut app.live_account.code_draft, None);
            if busy.is_some() {
                d.progress(None, "Signing in");
            } else {
                note(ui, app, d.width());
            }
        });
        let off = busy.or_else(|| {
            if live_proto::Gamertag::new(app.live_account.gamertag_draft.trim()).is_err() {
                Some("Enter your Live gamertag")
            } else if live_proto::recovery::parse_code(&app.live_account.code_draft).is_none() {
                Some("Enter the six digits of your sign-in code")
            } else {
                None
            }
        });
        match d.action("live-sign-in", "Sign in", false, off) {
            Some(true) => {
                actions.push(Action::Live(LiveAction::SignIn {
                    gamertag: app.live_account.gamertag_draft.clone(),
                    code: std::mem::take(&mut app.live_account.code_draft),
                }));
                false
            }
            Some(false) => true,
            None => false,
        }
    });
    if !open {
        app.live_account.code_draft.clear();
    }
    app.live_account.open_menu = open;
}

fn note(ui: &Ui, app: &App, width: f32) {
    match &app.live_account.note {
        Some(Ok(words)) => feedback::explain(ui, Level::Info, &crate::plain::said(words), width),
        Some(Err(why)) => feedback::explain(ui, Level::Error, &crate::plain::said(why), width),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::live_account::tests::admin;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Press, Step};

    #[test]
    fn signing_out_and_cancelling_a_code_return_to_the_same_document() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        let mut app = App::new();
        app.live_account = admin();
        h.frames(&mut app, 4).unwrap();
        let front = app.front_page();
        app.dispatch(Action::Live(LiveAction::Menu));
        h.frames(&mut app, 4).unwrap();
        h.scene.find("###live-playlists").expect("an admin can manage playlists");
        h.step(&mut app, &Step::Click("###live-sign-out".into(), Press::Left)).unwrap();
        assert_eq!(app.shown_gamertag(), None);
        assert!(h.scene.find("###live-sign-out").is_err());
        app.live_menu_open();
        h.frames(&mut app, 4).unwrap();
        assert!(h.scene.find("###live-playlists").is_err());
        h.scene.find("##live-gamertag").unwrap();
        h.step(&mut app, &Step::Click("##live-code".into(), Press::Left)).unwrap();
        h.step(&mut app, &Step::Type("123".into())).unwrap();
        assert_eq!(app.live_account.code_draft, "123");
        h.step(&mut app, &Step::Click("###live-sign-in-cancel".into(), Press::Left)).unwrap();
        assert!(app.live_account.code_draft.is_empty());
        assert!(h.scene.find("##live-code").is_err());
        assert_eq!(app.front_page(), front);
    }
}
