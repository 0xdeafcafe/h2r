//! Editors beside the open scenario. The dock uses the same documents, undo
//! history, rendering and save commands as each editor's own window.

use dear_imgui_rs::{Ui, WindowFlags};
use map::FourCC;
use tags::repo::TagKey;

use super::{
    Studio, anim, cinematic_drafts, cinematics, controls, frame, game_script, hud, variants,
};
use crate::app::graph::Address;
use crate::app::{Action, App, Doc, ToolKind};
use crate::theme;
use crate::viewport::Gpu;

/// Retail Halo 1 is opened as a read-only reference, without a Halo 2 tag document.
pub(super) fn reference_tags(ui: &Ui, app: &App, label: &str, groups: &[&[u8; 4]]) -> bool {
    let Some(view) = app.halo1_view() else {
        return false;
    };
    let rows = view
        .editor_tags
        .iter()
        .filter(|(group, _)| groups.contains(&group));
    theme::group_header(ui, &format!("{label} ({})", rows.clone().count()));
    for (group, name) in rows {
        ui.text_disabled(std::str::from_utf8(group).unwrap_or_default());
        ui.same_line();
        ui.text(name);
    }
    controls::action_off(
        ui,
        "Open full editor",
        "level-reference-full",
        Some("The original Halo 1 map is read-only"),
    );
    true
}

/// A standalone tool can open on its library before it owns any document.
/// Leave the scenario link so the frame shows that library immediately.
fn open_tool(ui: &Ui, app: &mut App, tool: ToolKind, id: &str, actions: &mut Vec<Action>) {
    if controls::action(ui, "Open full editor", id) {
        app.frame.chain.restore(None);
        actions.push(Action::SetTool(tool));
    }
}

impl Studio {
    pub(super) fn level_cinematics(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if reference_tags(ui, app, "Camera tracks", &[b"trak"]) {
            return;
        }
        if theme::fold(ui, "Drafts", true) {
            cinematic_drafts::draw(ui, app, actions);
        }
        app.sync_cinematics();
        if let Some(cinematics::GameRequest::Start) = cinematics::draw(ui, app, actions) {
            self.play.play.request(crate::play::pair::Request::Play);
        }
    }

    pub(super) fn level_animations(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        if reference_tags(ui, app, "Animation graphs", &[b"antr", b"magy"]) {
            return;
        }
        app.sync_tags();
        let rev = app.session.world_rev();
        let group = FourCC(*b"jmad");
        let graph = self
            .anim
            .level_graph
            .filter(|(world, _)| *world == rev)
            .and_then(|(_, id)| app.tags.tag(id))
            .filter(|t| t.group == group);
        let count = app.tags.tags().iter().filter(|t| t.group == group).count();
        theme::group_header(ui, &format!("Animation graphs ({count})"));
        let Some(graph) = graph else {
            if let Some(why) = &app.tags.error {
                ui.text_wrapped(why);
            }
            if count == 0 {
                controls::action_off(
                    ui,
                    "Open full editor",
                    "level-anim-none",
                    Some("This level has no animation graph to edit"),
                );
            }
            // Reading poses can be expensive. Show the real inventory first.
            for tag in app.tags.tags().iter().filter(|t| t.group == group) {
                let size = format!("{} KiB", tag.size.div_ceil(1024));
                let row = theme::TreeRow {
                    icon: Some(theme::type_glyph::tag(group)),
                    label: tag.name.rsplit(['/', '\\']).next().unwrap_or(&tag.name),
                    trailing: Some(tag.elsewhere.as_deref().unwrap_or(&size)),
                    ..Default::default()
                };
                if theme::tree_row(ui, &format!("level-graph-{}", tag.id.0), row) {
                    self.anim.level_graph = Some((rev, tag.id));
                }
                ui.set_item_tooltip(&tag.name);
            }
            return;
        };
        let mut id = graph.id;
        theme::type_glyph::lead(ui, theme::type_glyph::tag(group));
        let width = ui.content_region_avail()[0];
        let name = graph.name.rsplit(['/', '\\']).next().unwrap_or(&graph.name);
        let name = controls::fit_text(ui, name, (width - 32.0).max(0.0));
        if let Some(_combo) = theme::combo(ui, "##level-graphs", &name, width) {
            for tag in app.tags.tags().iter().filter(|t| t.group == group) {
                if ui
                    .selectable_config(format!("{}##graph-{}", tag.name, tag.id.0))
                    .selected(id == tag.id)
                    .build()
                {
                    id = tag.id;
                    self.anim.level_graph = Some((rev, id));
                }
            }
        }
        // Animation's shared decoder reads the shown map. The graph picker is
        // explicitly level-scoped even after a repository visit.
        if app.browsing().is_some() {
            app.browse_tags(None);
        }
        if controls::action(ui, "Open full editor", "level-anim-full")
            && let Some(tag) = app.tags.tag(id)
        {
            let address = Address::tag(&TagKey::new(group, tag.name.clone()));
            frame::hop(app, address);
            return;
        }
        if let Some(action @ Action::SaveAnimation { .. }) = app.doc_save_action(Doc::Tag(id)) {
            ui.same_line();
            if controls::action(ui, "Save clip", "level-anim-save") {
                actions.push(action);
            }
        }
        theme::panel_pane(
            ui,
            "##level-animation-body",
            0.0,
            WindowFlags::HORIZONTAL_SCROLLBAR,
            || {
                anim::draw_graph(ui, app, gpu, &mut self.anim, id);
            },
        );
    }

    pub(super) fn level_hud(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        if reference_tags(
            ui,
            app,
            "HUD definitions",
            &[b"unhi", b"wphi", b"grhi", b"hudg", b"hud#"],
        ) {
            return;
        }
        let rev = app.session.world_rev();
        let same = app
            .hud
            .session
            .as_ref()
            .zip(app.session.source())
            .is_some_and(|(hud, level)| hud.source == *level);
        if !same {
            let first = self.hud.attempted_level != Some(rev);
            let load = first && !app.hud.is_dirty();
            self.hud.attempted_level = Some(rev);
            if load || controls::action(ui, "Load level HUDs", "level-hud-load") {
                actions.push(Action::InLevelPanel(Box::new(Action::HudOpenLevel)));
            }
            // A protected HUD document can belong to another map. The dock
            // still shows this level's actual definitions until the user switches.
            app.sync_tags();
            for tag in app
                .tags
                .tags()
                .iter()
                .filter(|t| matches!(&t.group.0, b"nhdt" | b"hudg"))
            {
                theme::type_glyph::lead(ui, theme::type_glyph::tag(tag.group));
                ui.text(&tag.name);
            }
            open_tool(ui, app, ToolKind::Hud, "level-hud-full", actions);
            return;
        }
        open_tool(ui, app, ToolKind::Hud, "level-hud-full", actions);
        ui.same_line();
        if controls::picker(ui, "New HUD tag", "level-new-hud")
            && let Some(map) = app.session.map_name().map(str::to_owned)
        {
            super::new_tag::open(app, crate::app::assets::NewTagScope::Hud(map));
        }
        // Keep a long HUD/weapon widget list from pushing the image off screen.
        let height = (ui.content_region_avail()[1] * 0.3).clamp(96.0, 192.0);
        theme::fixed_pane(ui, "##level-hud-tree", [0.0, height], || {
            hud::contents(ui, app, &mut self.hud, &self.fonts, actions);
        });
        theme::panel_pane(
            ui,
            "##level-hud-body",
            0.0,
            WindowFlags::HORIZONTAL_SCROLLBAR,
            || {
                if theme::fold(ui, "Preview", true) {
                    hud::preview_at(ui, app, &mut self.hud, &self.fonts, gpu, actions, true);
                }
                hud::inspector(ui, app, &mut self.hud, &self.fonts, self.dialogs, actions);
            },
        );
    }

    pub(super) fn level_game_types(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if let Some(view) = app.halo1_view() {
            theme::group_header(ui, "Game types by placement");
            for placement in &view.placements {
                if let Some((_, modes)) = placement
                    .fields
                    .iter()
                    .find(|(name, _)| *name == "game types")
                {
                    theme::kv(ui, &placement.label, modes);
                }
            }
            controls::action_off(
                ui,
                "Open full editor",
                "level-reference-modes",
                Some("The original Halo 1 map is read-only"),
            );
            return;
        }
        ui.align_text_to_frame_padding();
        ui.text_disabled("Start mode");
        ui.same_line();
        self.play.mode_picker(ui, app);
        let on = usize::from(self.variants.level_rules);
        if let Some(view) =
            controls::segmented(ui, &["Variants", "Rules script"], "level-gametypes", on)
        {
            self.variants.level_rules = view == 1;
        }
        if self.variants.level_rules {
            // Register the document before the text editor opens a starter or file.
            if !app.rules.opened {
                app.rules.opened = true;
                app.sync_tool_tabs(false);
            }
            if controls::action(ui, "Open full editor", "level-rules-full") {
                actions.push(Action::OpenDoc(Doc::Rules));
            }
            if !app.rules_view.enabled {
                ui.same_line();
                if controls::action(ui, "Save script", "level-rules-save") {
                    actions.push(Action::SaveRules);
                }
            }
            theme::panel_pane(
                ui,
                "##level-rules",
                0.0,
                WindowFlags::HORIZONTAL_SCROLLBAR,
                || {
                    game_script::window(ui, app, &self.fonts, self.dialogs);
                },
            );
            return;
        }
        app.ensure_variants();
        open_tool(ui, app, ToolKind::Variants, "level-variants-full", actions);
        ui.same_line();
        let save = app.doc_save_action(Doc::Variant);
        if controls::action_off(
            ui,
            "Save variant",
            "level-variant-save",
            save.is_none().then_some("Choose an editable variant"),
        ) && let Some(save) = save
        {
            actions.push(save);
        }
        let mut edits = Vec::new();
        let selected = app.variants.as_ref().is_some_and(|v| v.current().is_some());
        let height = if selected {
            (ui.content_region_avail()[1] * 0.35).clamp(150.0, 240.0)
        } else {
            0.0
        };
        theme::fixed_pane(ui, "##level-variant-library", [0.0, height], || {
            variants::list(ui, app, &mut self.variants, &self.fonts, &mut edits);
        });
        if selected {
            theme::panel_pane(
                ui,
                "##level-variant-settings",
                0.0,
                WindowFlags::HORIZONTAL_SCROLLBAR,
                || {
                    variants::settings(ui, app, &mut self.variants, &self.fonts, &mut edits);
                    if theme::fold(ui, "Checks and sharing", false) {
                        variants::inspector(
                            ui,
                            app,
                            &mut self.variants,
                            &self.fonts,
                            self.dialogs,
                            &mut edits,
                        );
                    }
                },
            );
        }
        actions.extend(
            edits
                .into_iter()
                .map(|edit| Action::InLevelPanel(Box::new(edit))),
        );
    }
}
