//! Account > Codex (docs/apps/studio/codex-link.md): the link to the
//! user's Codex account, drawn under the Live account in the Account menu.
//! Every button runs what `codex.*` runs (`crate::codex_link`,
//! `App::codex_test`); the menu never sees the credentials. The status is
//! read on a thread of its own (`CodexLink::refresh_if_stale`), so opening
//! the menu never waits on the CLI.

use dear_imgui_rs::Ui;

use super::controls;
use crate::app::App;
use crate::codex_link::{SUGGESTED_MODELS, Status};
use crate::theme::icon;

/// The Codex section of the Account menu.
pub(super) fn section(ui: &Ui, app: &mut App) {
    app.codex_settings();
    app.codex.refresh_if_stale();
    ui.separator();
    ui.text(format!("{} Codex makes the pictures", icon::SPARKLES));
    let Some((st, _)) = app.codex.status_cached() else {
        ui.text_disabled("Asking Codex...");
        return;
    };
    state(ui, app, &st);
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
    if controls::action_off(ui, "New asset...", "bar-codex-new-asset", None) {
        app.new_asset.form.open = true;
    }
    ui.set_item_tooltip("Make a texture, icon, decal or sprite with Codex");
    test_line(ui, app);
    match app.new_asset.codex_note.clone() {
        Some(Ok(line)) => ui.text_disabled(line),
        Some(Err(line)) => crate::ui::states::failed(ui, "Codex did not do that", line),
        None => {}
    }
}

/// Installed, signed in or out, and the buttons that change it.
fn state(ui: &Ui, app: &mut App, st: &Status) {
    if !st.installed {
        let why = st.fix().unwrap_or_default();
        crate::ui::states::failed(ui, "Codex is not installed", why);
        return;
    }
    ui.text_disabled(st.version.as_deref().unwrap_or("Codex"));
    if app.codex.signing_in() {
        ui.text(format!("{} Finish signing in, in your browser", icon::USERS));
        if controls::action_off(ui, "Cancel sign-in", "bar-codex-cancel", None) {
            app.codex.cancel_sign_in();
        }
        return;
    }
    if st.signed_in {
        let who = st.account_label.as_deref().unwrap_or("an account");
        ui.text(format!("{} Signed in with {who}", icon::USERS));
        if st.account.as_deref() == Some("api_key") {
            ui.text_disabled("An API key: pictures need a ChatGPT sign-in");
        }
        if controls::action_off(ui, "Sign out", "bar-codex-sign-out", None) {
            app.new_asset.codex_note = Some(match app.codex.sign_out() {
                Ok(_) => Ok("Signed out of Codex".to_owned()),
                Err(e) => Err(e.message),
            });
        }
        ui.set_item_tooltip("Runs `codex logout`: Studio forgets nothing, Codex does");
    } else {
        ui.text(format!("{} Signed out of Codex", icon::USERS));
        if let Some(note) = app.codex.login_note() {
            ui.text_disabled(note);
        }
        if controls::action_off(ui, "Sign in", "bar-codex-sign-in", None) {
            app.new_asset.codex_note = Some(match app.codex.sign_in() {
                Ok(line) => Ok(line),
                Err(e) => Err(e.message),
            });
        }
        ui.set_item_tooltip("Runs `codex login`: your browser opens for ChatGPT's sign-in");
    }
}

/// The model pictures are made with: Codex's own, or one of a short list;
/// any other name is `codex.model`'s.
fn model(ui: &Ui, app: &mut App) {
    let chosen = app.codex.model();
    ui.text_disabled(match &chosen {
        Some(m) => format!("Model: {m}"),
        None => "Model: Codex's own default".to_owned(),
    });
    let mut options = vec!["Default"];
    options.extend(SUGGESTED_MODELS.iter().copied());
    let at = match &chosen {
        None => 0,
        Some(m) => SUGGESTED_MODELS.iter().position(|s| *s == m.as_str()).map_or(usize::MAX, |i| i + 1),
    };
    if let Some(i) = controls::segmented(ui, &options, "bar-codex-model", at) {
        let pick = (i > 0).then(|| options[i]);
        app.new_asset.codex_note = match app.codex.set_model(pick) {
            Ok(()) => None,
            Err(e) => Some(Err(e)),
        };
    }
}

/// The Test button's picture, while it runs and when it ended.
fn test_line(ui: &Ui, app: &mut App) {
    let t = app.codex_test_json();
    match t["state"].as_str() {
        Some("running") => ui.text_disabled("Test picture: drawing..."),
        Some("done") => ui.text_disabled(format!("{} Test picture made", icon::CHECK)),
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
