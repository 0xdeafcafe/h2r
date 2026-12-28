//! The ten Studio surfaces at both reference sizes, at 1x.
//! Report all findings after the last PNG.
use super::*;
use crate::app::Action;
use crate::app::frame::Drawer;
use crate::app::shell_tests::Temp;

struct Shots {
    dir: std::path::PathBuf,
    problems: Vec<String>,
}

impl Shots {
    fn save(&mut self, h: &mut Headless, app: &mut App, screen: &str, targets: &[&str]) {
        let [w, height] = h.size;
        let file = format!("framed-{screen}-{w}x{height}.png");
        if let Err(e) = h.frames(app, 5) {
            // Recoverable ImGui errors arrive after the draw was submitted.
            self.problems.push(format!("{file}: {e}"));
        }
        if let Err(e) = h.save_drawn(&self.dir.join(&file)) {
            self.problems.push(format!("{file}: {e}"));
        }
        for target in targets {
            if let Err(e) = h.scene.find(target) {
                self.problems.push(format!("{file}: {e}"));
            }
        }
    }

    fn step(&mut self, h: &mut Headless, app: &mut App, step: Step) {
        if let Err(e) = h.step(app, &step) {
            self.problems.push(format!("{:?}: {e}", h.size));
        }
    }

    fn pages(&mut self, h: &mut Headless, t: &Temp) {
        let mut bare = App::new();
        bare.set_data_root(t.0.join("empty"));
        bare.load_session_snapshot();
        self.save(h, &mut bare, "home-empty", &["win:screen-home"]);

        let mut level = frame_sidebar_shots::opened_level(t);
        // Opening a level brings World forward on its first frame. Let
        // the document strip settle before choosing Home on that strip.
        if let Err(e) = h.frames(&mut level, 4) {
            self.problems.push(format!("{:?}: {e}", h.size));
        }
        self.step(h, &mut level, Step::Click("##document-tabs>###page-home".into(), Button::Left));
        self.save(h, &mut level, "home-level", &["win:screen-home", "###document-Map"]);

        let mut games = App::new();
        games.set_data_root(t.0.join("games"));
        crate::app::home_attention::failed_import_fixture(&mut games);
        if let Err(e) = games.open_page("games") {
            self.problems.push(e);
        }
        self.save(h, &mut games, "games", &["win:screen-games", "##games-row-"]);
        games.frame.drawer = Some(Drawer::Console);
        if let Err(e) = h.frames(&mut games, 3) {
            self.problems.push(format!("{:?}: {e}", h.size));
        }
        self.step(h, &mut games, Step::Click("###console-view-2".into(), Button::Left));
        self.save(h, &mut games, "drawer", &["log-copy-all"]);
        if let Err(e) = h.frames(&mut level, 3) {
            self.problems.push(format!("{:?}: {e}", h.size));
        }
        self.step(h, &mut level, Step::Click("##menu-row>###menus-head-3".into(), Button::Left));
        self.save(h, &mut level, "popover", &["###menu-scripts"]);
    }

    fn changes(&mut self, h: &mut Headless, t: &Temp) {
        let context = format!("{:?}", h.size);
        let mut app = history_shots::with_changes(h, &t.0, &context, &mut self.problems);
        history_shots::show_history(h, &mut app);
        self.save(h, &mut app, "history", &["win:screen-history", "##history-save-name", "##changes-undo-it"]);
        app.past.page.saves_open = false;
        let package = app.changes_package();
        app.open_page(&format!("package:{package}")).unwrap();
        app.changes_page.view = crate::app::changes_view::View::Changes;
        let first = app.changes_held().keys().into_iter().next();
        app.changes_page.pick(first);
        if let Err(e) = h.frames(&mut app, 3) {
            self.problems.push(format!("{context}: {e}"));
        }
        self.step(h, &mut app, Step::Click("##changes-move-to".into(), Button::Left));
        self.save(h, &mut app, "dialog", &["##changes-move-ok"]);
    }

    fn tag(&mut self, h: &mut Headless, t: &Temp) {
        let (mut app, ..) = crate::app::tag_tests::app(&t.0);
        app.frame.aside_folded = false;
        if let Err(e) = tag_fixes_shots::tag_data(h, &mut app) {
            self.problems.push(format!("{:?}: {e}", h.size));
        }
        self.save(h, &mut app, "tag-data", &["win:##tag-form", "##status-row>###live", "win:###pane-tag-library"]);
    }

    fn world(&mut self, h: &mut Headless, t: &Temp) {
        let mut app = frame_sidebar_shots::opened_level(t);
        let _picture = tests::publish_world_picture(h, &mut app, "depth");
        if let Err(e) = h.frames(&mut app, 3) {
            self.problems.push(format!("{:?}: {e}", h.size));
        }
        app.choose_level_tab(crate::app::level_tab::LevelTab::Outliner);
        app.dispatch(Action::Select(Some((scenario_edit::BlockKind::NetgameFlags, 0))));
        app.dispatch(Action::FocusSelected);
        self.save(h, &mut app, "world", &["win:screen-world", "win:pane-world-properties", "placed-tools"]);
        if !h.studio.level_shows_game() || h.studio.viewport.shown().is_none() {
            self.problems.push(format!("{:?}: missing World picture", h.size));
        }
    }
}

#[test]
fn studio_depth_comparison() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = frame_shots::out_dir().join("depth");
    std::fs::create_dir_all(&dir).unwrap();
    let mut shots = Shots { dir, problems: Vec::new() };
    for size in [[1440.0, 900.0], [1100.0, 760.0]] {
        // A fresh context keeps a menu, modal or fake World link
        // out of the next fixture. A broken fixture cannot cancel
        // the remaining comparisons.
        let groups: [fn(&mut Shots, &mut Headless, &Temp); 4] =
            [Shots::pages, Shots::changes, Shots::tag, Shots::world];
        for (i, draw) in groups.into_iter().enumerate() {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let Some(mut h) = gate::renderer(size, 1.0) else { return };
                let t = Temp::new(&format!("depth-{}-{i}", size[0]));
                draw(&mut shots, &mut h, &t);
            }));
            if result.is_err() {
                shots.problems.push(format!("{size:?} fixture {i} panicked"));
            }
        }
    }
    assert!(shots.problems.is_empty(), "{:#?}", shots.problems);
}
