//! Test level, below the presets. The selection follows the level that
//! actually opened, even when an edit held up a request or a read failed.

use scenario_edit::BlockKind;

use crate::app::App;
use crate::ui::kit::card::{self, Card};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{feedback, field, things};
use crate::ui::screens::world::mode;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Levels {
    find: String,
}

/// Count placed flag stands, including those for other flag settings.
/// Return points, bomb spawns and hills are in the same block.
fn stands(app: &App) -> Option<String> {
    let scenario = app.session.scenario()?;
    let block = BlockKind::NetgameFlags;
    let n = (0..scenario.block(block).len())
        .filter(|&i| scenario.get(block, i, "type").ok().and_then(|v| v.as_int()) == Some(0))
        .count();
    Some(if n == 1 { "1 flag".into() } else { format!("{n} flags") })
}

impl Levels {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, area);
        dock.top(size::BAND, |area| things::group(ui, "Test level", "", area.width()));
        dock.top(size::SEARCH, |area| {
            let tip = Tip::new("Find a level", "Searches multiplayer levels by name or file").key(Bound::Focused("Esc"));
            field::search(ui, "rules-level-find", tip, "Find a level", &mut self.find, area.width());
        });
        let list = dock.rest();
        list.scroll(ui, "##rules-level-list", |col| col.put(|width| self.rows(cx, [width, list.height()])));
    }

    fn rows(&self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let ui = cx.ui;
        let mut levels = cx.app.test_levels();
        if levels.is_empty() {
            let open = ("Open a level", "Choose a multiplayer level from your disc", mode::levels_key());
            if feedback::empty_keyed(ui, "rules-level-open", Icon::Level, "No multiplayer levels", "", Some(open), room) {
                mode::to_levels(cx);
            }
            return;
        }

        let query = self.find.trim().to_lowercase();
        levels.retain(|l| l.name.to_lowercase().contains(&query) || l.map.to_lowercase().contains(&query));
        if levels.is_empty() {
            feedback::empty(ui, "rules-level-none", Icon::Search, "No matching levels", "", None, room);
            return;
        }
        levels.sort_by_cached_key(|l| (!l.current, l.name.to_lowercase()));
        let off = cx.app.test_level_off();
        let width = ui.content_region_avail()[0];
        for level in levels {
            let id = format!("rules-level-{}", level.map);
            let picture = if ui.is_rect_visible([width, card::CHOICE]) {
                level.picture.as_ref().and_then(|pic| {
                    let texture = cx.studio.map_list.picture(cx.gpu, &id, pic)?;
                    Some((texture, [pic.width, pic.height]))
                })
            } else {
                None
            };
            let note = if level.current { stands(cx.app) } else { None };
            let note = note.as_deref().unwrap_or("Halo 2");
            let texture = picture.map(|p| p.0);
            let does = if level.current { "This is the open level" } else { "Opens this level to try the game type" };
            let card = Card {
                id: &id,
                tip: Tip::new(&level.name, does).note(note).picture(texture),
                note,
                picture: texture,
                icon: Icon::Level,
                selected: level.current,
                off,
            };
            let hit = match picture {
                Some(picture) => card.drawn(ui, width, size::VALUE_ROW_INLINE, |[x, y], [w, h]| {
                    card::cover(ui, picture, [x - 0.5 * w, y - 0.5 * h], [x + 0.5 * w, y + 0.5 * h], [0.5; 2]);
                }),
                None => card.choice(ui, width),
            };
            if hit.clicked && !level.current && off.is_none() {
                level.open(cx.app, cx.actions);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::{BlockKind, Command, Value};

    use crate::app::game_setup::game_type::Lens;
    use crate::app::map_cards::Kind;
    use crate::app::map_cards_tests::Temp;
    use crate::app::{Action, App};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    #[test]
    fn finding_and_opening_a_test_level_keeps_the_script() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let t = Temp::new("rules-test-level");
        for map in ["alpha", "beta"] {
            std::fs::write(t.0.join(format!("{map}.map")), scenario_edit::fixture::fixture()).unwrap();
        }
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(t.0.clone()));
        app.wait_loads();
        app.wait_cards();
        app.set_map_lists_for_test(&[
            ("alpha", "First", Some(Kind::Multiplayer)),
            ("beta", "Second", Some(Kind::Multiplayer)),
            ("mission", "Story", Some(Kind::Campaign)),
        ], &[]);
        app.game_type_open("Slayer (built in)", None, Lens::Presets, true).unwrap();
        let draft = format!("{}\npreset \"Test\" {{\n    score_limit = 10\n}}\n", app.rules.text.trim_end());
        app.rules.set_text(draft.clone());
        h.frames(&mut app, 4).unwrap();
        let ([_, top, _, bottom], _) = h.scene.find("###rules-level-alpha").unwrap();
        assert_eq!(bottom - top, crate::ui::kit::card::CHOICE);
        assert!(h.scene.find("###rules-level-mission").is_err());
        let click = |id: &str| Step::Click(id.into(), Button::Left);
        h.step(&mut app, &click("##rules-level-find")).unwrap();
        h.step(&mut app, &Step::Type("SeCo".into())).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("###rules-level-alpha").is_err());
        h.step(&mut app, &click("###rules-level-beta")).unwrap();
        app.wait_loads();
        assert_eq!(app.loaded_map(), Some("beta"));
        assert_eq!(app.rules.text, draft);
        assert!(app.rules.dirty());
        app.game_type_lens(Lens::Presets);
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("###rules-level-beta").is_ok());
        assert!(app.test_levels().iter().any(|l| l.map == "beta" && l.current));

        // A map edit must go through the same review as Open level.
        app.session.apply(Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([9.0, 3.0, 3.0]))).unwrap();
        h.step(&mut app, &click("##rules-level-find")).unwrap();
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &click("###rules-level-alpha")).unwrap();
        assert!(matches!(app.pending(), Some(Action::SelectMap(name)) if name == "alpha"));
        assert_eq!(app.loaded_map(), Some("beta"));
        assert!(app.session.is_dirty());
    }
}
