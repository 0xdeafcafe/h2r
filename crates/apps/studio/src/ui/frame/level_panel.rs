//! Read-only levels use the World's layout and picture. Only the pane
//! contents differ: a reference has no editable scenario or tag document.
use super::*;
use crate::app::dock::{Area, Panel};
use crate::app::level_tab::LevelTab;
use crate::ui::{interact, kit, screens};
use crate::ui::kit::icon::Icon;
use crate::ui::shell::{Bars, Cx, Pane, Place, Screen, Status};

/// A face or pixel belongs to the level, even when it came from a live pick.
pub(in crate::ui) fn face(app: &App) -> Option<&str> {
    let Address::Other { kind, rest } = &app.frame.chain.current()?.address else { return None };
    (kind == "game" && crate::app::inspect::place_of(rest) != crate::app::inspect::Place::Other).then_some(rest)
}

impl Studio {
    pub(in crate::ui) fn world_has(app: &App) -> bool {
        let Some(link) = app.frame.chain.current() else { return true };
        scenario_head(link) || face(app).is_some()
            || matches!(&link.address, Address::Other { kind, .. }
                if kind == "place" || kind == "brush" || kind == crate::app::plan_marks::KIND)
    }

    pub(in crate::ui) fn world_lens(app: &mut App) {
        if let Some(link) = app.frame.chain.current()
            && scenario_head(link)
            && let Some(tool) = LevelTab::of_lens(&link.lens)
        {
            app.choose_level_tab(tool);
        }
    }

    pub(in crate::ui) fn world_blockout(app: &App) -> Option<(String, String)> {
        let Address::Other { kind, rest } = &app.frame.chain.current()?.address else { return None };
        (kind == "brush" || kind == crate::app::plan_marks::KIND).then(|| (kind.clone(), rest.clone()))
    }

    /// The area browser is shared with the one-part Geometry editor.
    pub(in crate::ui) fn level_tool_body(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, tab: LevelTab, actions: &mut Vec<Action>) {
        if tab == LevelTab::Geometry {
            self.level_bsp(ui, app, gpu, actions);
        }
    }
}

pub(super) fn picture(cx: &mut Cx<'_, '_>) {
    let [x, y] = cx.ui.cursor_screen_pos();
    let [w, h] = cx.room;
    cx.app.frame.dock_seen.push((Panel::World, Area::new(x, y, w, h)));
    cx.studio.play.prepare_world(cx.app);
    let shown = cx.studio.take_world_picture(cx.app);
    cx.studio.draw_world_picture(cx.ui, cx.app, cx.gpu, shown, cx.actions);
    kit::touch::settle_cursor(cx.ui);
}

#[derive(Default)]
pub(in crate::ui) struct Reference {
    last: Option<(u64, LevelTab)>,
    selected: Option<(scenario_edit::BlockKind, usize)>,
}

impl Screen for Reference {
    fn id(&self) -> &'static str { "reference-level" }

    fn kept_as(&self, _: &App) -> &'static str { "world" }

    fn shows(&self, app: &App, page: Page) -> bool {
        page == Page::World && app.halo1_view().is_some() && Studio::world_has(app)
    }

    fn panes(&self, _: &App) -> Vec<Pane> {
        vec![
            Pane::new("level", "Level", Icon::Level, Place::Left),
            Pane::new("properties", "Properties", Icon::Settings, Place::Right),
            Pane::new("geometry", "Geometry", Icon::Mesh, Place::Right),
            Pane::new("characters", "Characters", Icon::Squad, Place::Right),
            Pane::new("camera-tracks", "Camera tracks", Icon::Camera, Place::Right),
        ]
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if id == "level" {
            cx.studio.reference_level(ui, cx.app, cx.actions, cx.focused);
            return;
        }
        kit::pane::window::inset(ui, id, cx.room, || match id {
            "properties" => {
                interact::panel(ui, interact::Panel::TagData);
                if let Some(view) = cx.app.halo1_view() {
                    cx.studio.halo1_inspector(ui, cx.app, view);
                }
            }
            "geometry" => cx.studio.level_bsp(ui, cx.app, cx.gpu, cx.actions),
            "characters" => cx.studio.level_encounters(ui, cx.app),
            "camera-tracks" => {
                crate::ui::level_editors::reference_tags(ui, cx.app, "Camera tracks", &[b"trak"]);
            }
            _ => {}
        });
    }

    fn bars(&self, _: &App) -> Bars { Bars { tools: true, strip: false } }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let requested = cx.studio.reference_menu.take();
        screens::reference_tools(cx, requested);
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        // Follow commands once. Closing, moving or folding a pane then sticks.
        let tab = cx.app.level_tab().unwrap_or_default();
        let now = Some((cx.app.session.world_rev(), tab));
        if self.last != now {
            let changed = self.last.is_some_and(|(rev, _)| rev == cx.app.session.world_rev());
            self.last = now;
            match tab {
                LevelTab::Geometry => cx.show_pane("geometry"),
                LevelTab::Encounters => cx.show_pane("characters"),
                LevelTab::Cinematics => cx.show_pane("camera-tracks"),
                LevelTab::Outliner if changed => cx.show_pane("level"),
                LevelTab::Outliner => {}
                _ => {
                    cx.app.info("This tool needs an editable Halo 2 level");
                    cx.app.choose_level_tab(LevelTab::Outliner);
                }
            }
        }
        let selected = cx.app.session.selected();
        if self.selected != selected {
            self.selected = selected;
            if selected.is_some() {
                cx.show_pane("properties");
            }
        }
        if std::mem::take(&mut cx.studio.more_asked.find) {
            interact::find(interact::Panel::Outliner);
        }
        if interact::find_requested(interact::Panel::Outliner) {
            cx.show_pane("level");
        }
        if std::mem::take(&mut cx.studio.more_asked.bsps) {
            cx.show_pane("geometry");
        }
        picture(cx);
    }

    fn status(&self, _: &App) -> Status {
        Status { hint: "Halo 1, read only. Pick a placement to see its properties.".into(), ..Status::default() }
    }
}
