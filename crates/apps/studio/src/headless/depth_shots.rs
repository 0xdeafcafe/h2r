//! Side-by-side Studio surface comparison with the same fixtures, sizes
//! and 1x scale for every look. Report findings after the last PNG.
use super::*;
use crate::app::Action;
use crate::app::frame::Drawer;
use crate::app::shell_tests::Temp;
use crate::theme::{Depth, with_depth};

struct Shots {
    dir: std::path::PathBuf,
    look: &'static str,
    problems: Vec<String>,
}

impl Shots {
    fn save(&mut self, h: &mut Headless, app: &mut App, screen: &str, targets: &[&str]) {
        let [w, height] = h.size;
        let file = format!("{}-{screen}-{w}x{height}.png", self.look);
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
            self.problems.push(format!("{} {:?}: {e}", self.look, h.size));
        }
    }

    fn pages(&mut self, h: &mut Headless, t: &Temp) {
        let mut bare = App::new();
        bare.set_data_root(t.0.join("empty"));
        bare.load_session_snapshot();
        self.save(h, &mut bare, "home-empty", &["win:##first-start"]);

        let mut level = frame_sidebar_shots::opened_level(t);
        // Opening a level brings World forward on its first frame. Let
        // the document strip settle before choosing Home on that strip.
        if let Err(e) = h.frames(&mut level, 4) {
            self.problems.push(format!("{} {:?}: {e}", self.look, h.size));
        }
        self.step(h, &mut level, Step::Click("##document-tabs>###page-home".into(), Button::Left));
        self.save(h, &mut level, "home-level", &["win:##first-start", "###document-Map"]);

        let mut games = games_tab_shots::app(t, "games");
        if let Err(e) = games.open_page("games") {
            self.problems.push(e);
        }
        self.save(h, &mut games, "games", &["win:page-body-games", "###games-row-source-"]);
        let mut imports = imports_shots::mixed(t);
        self.save(h, &mut imports, "imports", &["win:page-body-imports"]);
        imports.frame.drawer = Some(Drawer::Console);
        self.save(h, &mut imports, "drawer", &["log-copy-all"]);
        if let Err(e) = h.frames(&mut level, 3) {
            self.problems.push(format!("{} {:?}: {e}", self.look, h.size));
        }
        self.step(h, &mut level, Step::Click("##studio-bar>###bar-menu-modes".into(), Button::Left));
        self.save(h, &mut level, "popover", &["###bar-skulls"]);
    }

    fn changes(&mut self, h: &mut Headless, t: &Temp) {
        let context = format!("{} {:?}", self.look, h.size);
        let mut app = history_shots::with_changes(h, &t.0, &context, &mut self.problems);
        history_shots::show_history(h, &mut app);
        self.save(h, &mut app, "history", &["win:bench-packages", "###history-rename"]);
        self.step(h, &mut app, Step::Click("###history-rename".into(), Button::Left));
        self.save(h, &mut app, "dialog", &["##history-change-name"]);
    }

    fn tag(&mut self, h: &mut Headless, t: &Temp) {
        // Include a block so there is an outline where the page fits it.
        let (mut app, ..) = crate::app::tag_tests::app(&t.0);
        app.frame.aside_folded = false;
        if let Err(e) = tag_fixes_shots::tag_data(h, &mut app) {
            self.problems.push(format!("{} {:?}: {e}", self.look, h.size));
        }
        let mut targets = vec!["win:##tag-form", "win:##bench-status"];
        if app.tag_views.live.drawn.outline.is_some() {
            targets.extend(["win:##tag-outline", "##tag-aside-fold"]);
        }
        self.save(h, &mut app, "tag-data", &targets);
    }

    fn world(&mut self, h: &mut Headless, t: &Temp) {
        let mut app = frame_sidebar_shots::opened_level(t);
        let _picture = tests::publish_world_picture(h, &mut app, "depth");
        if let Err(e) = h.frames(&mut app, 3) {
            self.problems.push(format!("{} {:?}: {e}", self.look, h.size));
        }
        app.choose_level_tab(crate::app::level_tab::LevelTab::Outliner);
        app.dispatch(Action::Select(Some((scenario_edit::BlockKind::NetgameFlags, 0))));
        app.dispatch(Action::FocusSelected);
        self.save(h, &mut app, "world", &["win:viewport", "win:##outliner-properties", "props-copy"]);
        if !h.studio.level_shows_game() || h.studio.viewport.shown().is_none() {
            self.problems.push(format!("{} {:?}: missing World picture", self.look, h.size));
        }
    }
}

#[test]
fn studio_depth_comparison() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = frame_shots::out_dir().join("depth");
    std::fs::create_dir_all(&dir).unwrap();
    let mut shots = Shots { dir, look: "", problems: Vec::new() };
    for (name, look) in [("default", Depth::Default), ("tonal", Depth::Tonal), ("framed", Depth::Framed)] {
        shots.look = name;
        with_depth(look, || {
            for size in [[1440.0, 900.0], [1100.0, 760.0]] {
                // A fresh context keeps a menu, modal or fake World link
                // out of the next fixture. A broken fixture cannot cancel
                // the remaining comparisons.
                let groups: [fn(&mut Shots, &mut Headless, &Temp); 4] =
                    [Shots::pages, Shots::changes, Shots::tag, Shots::world];
                for (i, draw) in groups.into_iter().enumerate() {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let Some(mut h) = gate::renderer(size, 1.0) else { return };
                        let t = Temp::new(&format!("depth-{name}-{}-{i}", size[0]));
                        draw(&mut shots, &mut h, &t);
                    }));
                    if result.is_err() {
                        shots.problems.push(format!("{name} {size:?} fixture {i} panicked"));
                    }
                }
            }
        });
    }
    assert!(shots.problems.is_empty(), "{:#?}", shots.problems);
}
