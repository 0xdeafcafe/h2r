//! The Forge map variant document (`Doc::Forge`,
//! docs/apps/studio/studio-flow.md, "Forge variants and items"): the variant's
//! things as rows, and the fields the variant writes of the selected one
//! as text boxes. A box that loses focus after an edit sets the field
//! ([`ForgeAction::Set`]); the header's Undo, Redo and Save act on the
//! document (`app::forge_variants`).
use crate::ui::controls;
use std::collections::HashMap;

use dear_imgui_rs::Ui;
use forge_doc::Value as FieldValue;

use crate::app::forge_variants::{
    ForgeAction, Thing, target_text, things, value_from_text, value_text, value_type,
};
use crate::app::{Action, App, Doc};
use crate::theme::icon;

/// The window's UI-only state.
#[derive(Default)]
pub struct ForgeVariantUi {
    /// The variant the drafts are of.
    shown: Option<String>,
    /// A field's box by `<target>/<field>`: the value's text when the box
    /// was filled, and what the box holds. A value changed elsewhere (an
    /// undo, the API) fills the box again.
    drafts: HashMap<String, (String, String)>,
    /// Why the last text was not a value.
    error: Option<String>,
    /// The Live sign-in's boxes and the preview picture's path.
    gamertag: String,
    code: String,
    preview: String,
}

/// A thing's row: what it places, its block and where it comes from.
pub(crate) fn row_label(thing: &Thing) -> String {
    let item = thing.item().map_or_else(
        || thing.block.name().to_owned(),
        |tag| {
            let leaf = tag.path.rsplit('\\').next().unwrap_or(&tag.path).to_owned();
            format!("{leaf}  {}", thing.block.name())
        },
    );
    let origin = match (thing.added(), thing.removed) {
        (true, _) => "added",
        (false, true) => "removed from the map",
        (false, false) => "the map's own, edited",
    };
    format!("{item}  [{origin}]  {} fields", thing.fields.len())
}

/// The own game in Forge, under the header: what its `forge.things` last
/// said and a refresh, or the start that makes the document drive it
/// (docs/apps/studio/game-view.md, "Forge in the own game").
fn live(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let state = &app.forge_variants.live;
    if app.forge_game() {
        let listed = state.things.as_ref().map_or_else(
            || "reading its things".to_owned(),
            |t| format!("{} things, {} changed", t.len(), state.changed()),
        );
        ui.text(format!("Own game in Forge: {listed}. Place, move and delete go to it."));
        ui.same_line();
        if controls::ghost(ui, icon::ROTATE, "forge-live-refresh") {
            actions.push(Action::Forge(ForgeAction::Refresh));
        }
        ui.set_item_tooltip("Read the game's things again");
    } else if controls::ghost(ui, &format!("{} Start in Forge", icon::MAP), "forge-live-start") {
        actions.push(Action::Forge(ForgeAction::Play));
    }
    if let Some(e) = &state.error {
        crate::ui::states::failed(ui, "The game's Forge session did not take that", e);
    }
}

/// The Live account, under the header: who is signed in and the variant's
/// upload, or the gamertag and sign-in code that sign in
/// ([`crate::app::live_account`]).
fn live_account(ui: &Ui, app: &App, st: &mut ForgeVariantUi, actions: &mut Vec<Action>) {
    let off = app.live_account.busy().then_some("Live is busy with the last request");
    match app.shown_gamertag() {
        Some(who) => {
            ui.text(format!("{} Signed in to Live as {who}", icon::USERS));
            ui.same_line();
            if controls::ghost(ui, "Sign out", "forge-live-sign-out") {
                actions.push(Action::Forge(ForgeAction::LiveSignOut));
            }
            ui.set_item_tooltip("Forget this sign-in on this Mac");
            ui.set_next_item_width(280.0);
            ui.input_text("##forge-live-preview", &mut st.preview)
                .hint("Preview picture, a PNG of at most 512 KB (optional)")
                .build();
            ui.same_line();
            if controls::action_off(ui, "Upload to Live", "forge-live-upload", off) {
                actions.push(Action::Forge(ForgeAction::Upload {
                    preview: Some(st.preview.clone()).filter(|p| !p.trim().is_empty()),
                }));
            }
            ui.set_item_tooltip("Put this variant in your Live account's list");
        }
        None => {
            ui.set_next_item_width(160.0);
            ui.input_text("##forge-live-gamertag", &mut st.gamertag).hint("Gamertag").build();
            ui.same_line();
            ui.set_next_item_width(120.0);
            ui.input_text("##forge-live-code", &mut st.code).hint("Sign-in code").build();
            ui.same_line();
            if controls::action_off(ui, "Sign in to Live", "forge-live-sign-in", off) {
                actions.push(Action::Forge(ForgeAction::LiveSignIn {
                    gamertag: st.gamertag.clone(),
                    code: st.code.clone(),
                }));
            }
            ui.set_item_tooltip("Sign in with your gamertag and its sign-in code");
            ui.same_line();
            if controls::ghost(ui, "Upload to Live", "forge-live-upload") {
                actions.push(Action::Forge(ForgeAction::Upload { preview: None }));
            }
            ui.set_item_tooltip("Sign in first, then put this variant in your Live list");
        }
    }
    match &app.live_account.note {
        Some(Ok(line)) => ui.text_disabled(line),
        Some(Err(line)) => crate::ui::states::failed(ui, "Live did not take that", line),
        None => {}
    }
}

/// The window, when the front document is a Forge map variant.
pub fn window(ui: &Ui, app: &App, st: &mut ForgeVariantUi, actions: &mut Vec<Action>) {
    if app.front_doc() != Some(Doc::Forge) || app.tool != app.doc_tool(Doc::Forge) {
        return;
    }
    let Some(open) = &app.forge_variants.open else {
        return;
    };
    let asset = open.asset();
    if st.shown.as_deref() != Some(asset.as_str()) {
        *st = ForgeVariantUi {
            shown: Some(asset),
            ..ForgeVariantUi::default()
        };
    }
    let rows = things(&open.doc);
    super::frame::pane(ui.window("Forge variant###forge-variant"), dear_imgui_rs::WindowFlags::empty())
        .build(|| {
            ui.text(format!("{} {}", icon::MAP, open.doc.title));
            ui.same_line();
            ui.text_disabled(format!("map variant of {}", open.map));
            if !open.doc.author.is_empty() {
                ui.same_line();
                ui.text_disabled(format!("by {}", open.doc.author));
            }
            ui.text_disabled(match open.package() {
                Some(package) => format!("a map-variant item of {package}"),
                None => "saved in the game: Save adds it to the edit target as a map-variant item".to_owned(),
            });
            ui.text_disabled(format!(
                "{} things{}",
                rows.len(),
                if open.dirty() { "  (unsaved edits)" } else { "" }
            ));
            if let Some(e) = &st.error {
                crate::ui::states::failed(ui, "The variant was not changed", e);
            }
            live(ui, app, actions);
            live_account(ui, app, st, actions);
            ui.separator();
            if rows.is_empty() {
                ui.text_disabled("This variant places and edits nothing.");
            }
            let mut error = None;
            let mut edited = false;
            for thing in &rows {
                let target = target_text(thing.target);
                let focused = open.selected.as_deref() == Some(target.as_str());
                let selected = focused || open.selection.contains(&target);
                if ui
                    .selectable_config(format!("{}##forge-thing-{target}", row_label(thing)))
                    .selected(selected)
                    .build()
                {
                    actions.push(Action::Forge(if ui.io().key_ctrl() || ui.io().key_super() {
                        ForgeAction::ToggleSelection(target.clone())
                    } else {
                        ForgeAction::Select((!focused || !open.selection.is_empty()).then(|| target.clone()))
                    }));
                }
                if !focused {
                    continue;
                }
                ui.indent();
                ui.text_disabled(&target);
                for (field, value) in &thing.fields {
                    let key = format!("{target}/{field}");
                    let now = value_text(value);
                    let draft = st
                        .drafts
                        .entry(key.clone())
                        .or_insert_with(|| (now.clone(), now.clone()));
                    if draft.0 != now {
                        *draft = (now.clone(), now.clone());
                    }
                    ui.set_next_item_width(280.0);
                    ui.input_text(format!("{field}##forge-field-{key}"), &mut draft.1)
                        .build();
                    if ui.is_item_deactivated_after_edit() {
                        edited = true;
                        match value_from_text(value, &draft.1) {
                            // With the own game in Forge a new position is
                            // a move, which the game is sent.
                            Ok(FieldValue::Vec3(at)) if field == "position" && app.forge_game() => {
                                actions.push(Action::Forge(ForgeAction::Move {
                                    target: target.clone(),
                                    at: at.map(|f| f.get()),
                                }))
                            }
                            Ok(value) => actions.push(Action::Forge(ForgeAction::Set {
                                target: target.clone(),
                                field: field.clone(),
                                value,
                            })),
                            Err(e) => error = Some(format!("{field}: {e}")),
                        }
                    }
                    ui.same_line();
                    ui.text_disabled(value_type(value));
                }
                if thing.fields.is_empty() {
                    ui.text_disabled("The variant writes no field of this entry.");
                }
                if let Some(piece) = &thing.piece {
                    ui.text_disabled(format!("Block-out piece: {piece}"));
                }
                for note in &thing.notes {
                    ui.text_disabled(note);
                }
                if !thing.removed && controls::ghost(ui, "Delete", &format!("forge-delete-{target}")) {
                    actions.push(Action::Forge(ForgeAction::Delete { target: target.clone() }));
                }
                ui.unindent();
            }
            if edited {
                st.error = error;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_doc::{BlockKind, Endpoint, OpId, TagKey, Value};

    #[test]
    fn a_row_names_what_it_places_its_block_and_where_it_comes_from() {
        let mut thing = Thing {
            target: Endpoint::Added(OpId(1)),
            block: BlockKind::Crates,
            removed: false,
            fields: vec![(
                "palette index".to_owned(),
                Value::Tag(Some(TagKey {
                    group: "bloc".into(),
                    path: "objects\\invented\\crate".into(),
                })),
            )],
            notes: Vec::new(),
            piece: None,
        };
        let block = BlockKind::Crates.name();
        assert_eq!(row_label(&thing), format!("crate  {block}  [added]  1 fields"));
        thing.target = Endpoint::base(BlockKind::Crates, 4);
        thing.fields.clear();
        thing.removed = true;
        assert_eq!(row_label(&thing), format!("{block}  [removed from the map]  0 fields"));
    }
}
