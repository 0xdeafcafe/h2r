//! Account > Codex (docs/apps/studio/codex-link.md): the link to the
//! user's Codex account, drawn under the Live account in the Account menu
//! with a heading of its own: a status line, the sign-in and sign-out
//! button, the model as a short picker, then Test and New picture. Every
//! button runs what `codex.*` runs (`crate::codex_link`, `App::codex_test`),
//! and `shell.menus` names the section `codex`. The menu never sees the
//! credentials. The status is read on a thread of its own
//! (`CodexLink::refresh_if_stale`), so opening the menu never waits on the CLI.

use dear_imgui_rs::Ui;

use super::controls;
use crate::app::App;
use crate::codex_link::{SUGGESTED_MODELS, Status};
use crate::theme::{self, icon};

/// The Codex section of the Account menu.
pub(super) fn section(ui: &Ui, app: &mut App) {
    app.codex_settings();
    app.codex.refresh_if_stale();
    ui.separator();
    theme::group_header(ui, "Codex");
    ui.text_disabled("Makes the pictures: textures, icons, decals and sprites");
    let Some((st, _)) = app.codex.status_cached() else {
        controls::readout(ui, "Asking Codex...", None);
        return;
    };
    status_line(ui, app, &st);
    sign_button(ui, app, &st);
    if st.installed {
        model(ui, app);
    }
    let ready = st.ready();
    let off = (!ready).then_some("Codex has to be installed and signed in");
    if controls::action_off(ui, "Test", "bar-codex-test", off) {
        app.new_asset.codex_note = Some(match app.codex_test() {
            Ok(_) => Ok("Making a tiny test picture...".to_owned()),
            Err(e) => Err(e.to_string()),
        });
    }
    ui.set_item_tooltip("Make one tiny picture to see that Codex can draw");
    ui.same_line();
    if controls::action_off(ui, "New picture...", "bar-codex-new-asset", None) {
        app.new_asset.form.open = true;
    }
    ui.set_item_tooltip("Make a texture, icon, decal or sprite with Codex");
    test_line(ui, app);
    match app.new_asset.codex_note.clone() {
        Some(Ok(line)) => controls::readout(ui, &line, None),
        Some(Err(line)) => crate::ui::states::failed(ui, "Codex did not do that", line),
        None => {}
    }
}

/// The one line that says where the link stands.
fn status_line(ui: &Ui, app: &App, st: &Status) {
    if !st.installed {
        crate::ui::states::failed(ui, "Codex is not installed", st.fix().unwrap_or_default());
        return;
    }
    let version = st.version.as_deref().unwrap_or("Codex");
    if app.codex.signing_in() {
        controls::readout(ui, &format!("{} Finish signing in, in your browser \u{b7} {version}", icon::USERS), None);
    } else if st.signed_in {
        let who = st.account_label.as_deref().unwrap_or("an account");
        controls::readout(ui, &format!("{} Signed in with {who} \u{b7} {version}", icon::USERS), Some(theme::OK));
        if st.account.as_deref() == Some("api_key") {
            controls::readout(ui, "An API key: pictures need a ChatGPT sign-in", Some(theme::WARN));
        }
    } else {
        controls::readout(ui, &format!("{} Signed out \u{b7} {version}", icon::USERS), Some(theme::WARN));
        if let Some(note) = app.codex.login_note() {
            controls::readout(ui, &note, None);
        }
    }
}

/// Sign in, Sign out or Cancel sign-in, whichever the link is waiting for.
fn sign_button(ui: &Ui, app: &mut App, st: &Status) {
    if !st.installed {
        return;
    }
    if app.codex.signing_in() {
        if controls::action_off(ui, "Cancel sign-in", "bar-codex-cancel", None) {
            app.codex.cancel_sign_in();
        }
    } else if st.signed_in {
        if controls::action_off(ui, "Sign out", "bar-codex-sign-out", None) {
            app.new_asset.codex_note = Some(match app.codex.sign_out() {
                Ok(_) => Ok("Signed out of Codex".to_owned()),
                Err(e) => Err(e.message),
            });
        }
        ui.set_item_tooltip("Runs `codex logout`: Studio forgets nothing, Codex does");
    } else {
        if controls::action_off(ui, "Sign in", "bar-codex-sign-in", None) {
            app.new_asset.codex_note = Some(match app.codex.sign_in() {
                Ok(line) => Ok(line),
                Err(e) => Err(e.message),
            });
        }
        ui.set_item_tooltip("Runs `codex login`: your browser opens for ChatGPT's sign-in");
    }
}

/// The model pictures are made with: Codex's own or one of a short list,
/// as a short picker; any other name is `codex.model`'s.
fn model(ui: &Ui, app: &mut App) {
    let chosen = app.codex.model();
    ui.text_disabled("Model");
    ui.same_line();
    let shown = chosen.clone().unwrap_or_else(|| "Default".to_owned());
    let mut pick: Option<Option<&str>> = None;
    if let Some(_list) = controls::field_menu(ui, &shown, "bar-codex-model", "The model Codex draws pictures with") {
        if ui.selectable_config("Default##bar-codex-model-default").selected(chosen.is_none()).build() {
            pick = Some(None);
        }
        ui.set_item_tooltip("Codex's own choice");
        for m in SUGGESTED_MODELS {
            if ui.selectable_config(format!("{m}##bar-codex-model-{m}")).selected(chosen.as_deref() == Some(*m)).build() {
                pick = Some(Some(*m));
            }
        }
    }
    if let Some(p) = pick {
        app.new_asset.codex_note = match app.codex.set_model(p) {
            Ok(()) => None,
            Err(e) => Some(Err(e)),
        };
    }
}

/// The Test button's picture, while it runs and when it ended.
fn test_line(ui: &Ui, app: &mut App) {
    let t = app.codex_test_json();
    match t["state"].as_str() {
        Some("running") => controls::readout(ui, "Test picture: drawing...", None),
        Some("done") => controls::readout(ui, &format!("{} Test picture made", icon::CHECK), Some(theme::OK)),
        Some("failed") => {
            let why = format!(
                "{} {}",
                t["why"].as_str().unwrap_or(""),
                t["fix"].as_str().unwrap_or("")
            );
            crate::ui::states::failed(ui, "The test picture was not made", why);
        }
        _ => {}
    }
}
