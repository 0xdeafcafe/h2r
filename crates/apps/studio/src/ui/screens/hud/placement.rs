//! The selected piece in four windows, then the evidence for the rules
//! used to place it.

use std::collections::BTreeSet;
use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId};
use hud_edit::Mode;
use hud_edit::place::{Proof, RULES};
use hud_edit::shapes::{self, Cell, WINDOWS};

use super::Facts;
use crate::app::Action;
use crate::app::map_pack::Picture;
use crate::app::menus::{MenusAction, Size};
use crate::app::pieces::{Front, Piece, SIZE, Show};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::form;
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tile::{Plate, Projection, projections};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

/// One isolated layer serves every window, even while the preview changes
/// shape. Only the piece, its state or its drawing can change those pixels.
#[derive(Default)]
pub(super) struct Placement {
    layer: Option<(Front, u64, String, Arc<Picture>)>,
    focus: Option<usize>,
    rules: bool,
}

struct Choice {
    name: &'static str,
    size: Size,
    centred: bool,
    cell: Cell,
    /// The player's portion of the layer at 4:3.
    source: [f32; 2],
}

fn choices(mode: Mode) -> [Choice; 4] {
    let (cells, _) = shapes::cells(&WINDOWS, &[mode]);
    [
        ("4:3", Size::Tv, false, 0),
        ("16:9 · Edges", Size::Hd, false, 1),
        ("21:9 · Edges", Size::Wide, false, 2),
        ("21:9 · Centred", Size::Wide, true, 2),
    ].map(|(name, size, centred, n)| Choice {
        name, size, centred,
        cell: Cell { at: [0; 2], ..cells[n] },
        source: cells[0].size.map(|v| v as f32),
    })
}

impl Choice {
    fn project(&self, piece: &Piece) -> Projection {
        let frame = self.cell.frame(!self.centred);
        let [x, y] = self.cell.offset(piece.anchor, !self.centred).map(|v| v as f32);
        let [l, t, r, b] = piece.at;
        Projection {
            pixels: self.cell.size.map(|v| v as f32),
            frame: [frame.x0, frame.y0, frame.x1, frame.y1],
            layer: [x, y, x + self.source[0], y + self.source[1]],
            uv: [0, 1].map(|i| self.source[i] / SIZE[i]),
            piece: [x + l, y + t, x + r, y + b],
        }
    }

    fn selected(&self, cx: &Cx<'_, '_>) -> bool {
        let app = &cx.app;
        !app.shapes.on && !app.menus.apart && app.board.show == Show::Now
            && app.menus.window().size == self.cell.of.size
            && (self.size == Size::Tv || self.centred == app.shapes.centred)
    }

    fn choose(&self, cx: &mut Cx<'_, '_>) {
        if cx.app.menus.apart {
            cx.actions.push(Action::Menus(MenusAction::Apart(false)));
        }
        cx.app.shapes.centred = self.centred;
        cx.actions.push(Action::Menus(MenusAction::Size(self.size)));
    }
}

/// How a rule is known, in words, and the mark of it.
fn known(proof: Proof) -> (&'static str, Level) {
    match proof {
        Proof::Engine => ("Read in the game's code", Level::Done),
        Proof::Seen => ("Seen in the game", Level::Info),
        Proof::Assumed => ("Assumed", Level::Warning),
    }
}

impl Placement {
    fn picture(&mut self, cx: &mut Cx<'_, '_>, front: &Front, p: &Piece) -> Option<TextureId> {
        if !p.drawn {
            return None;
        }
        let rev = cx.app.flat_rev(front)?;
        if self.layer.as_ref().is_none_or(|(was, at, id, _)| was != front || *at != rev || *id != p.id) {
            let rgba = cx.app.menus_sheet(front, &BTreeSet::from([p.id.as_str()]))?;
            let [width, height] = SIZE.map(|v| v as u32);
            self.layer = Some((front.clone(), rev, p.id.clone(), Arc::new(Picture { width, height, rgba })));
        }
        cx.studio.map_list.picture(cx.gpu, "hud-selected-layer", &self.layer.as_ref()?.3)
    }

    fn compare(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, p: &Piece) {
        let ui = cx.ui;
        let picture = self.picture(cx, &f.front, p);
        let ground = cx.app.hud_design_ground(cx.gpu).0.and_then(|still| {
            cx.studio.map_list.picture(cx.gpu, "hud-placement-ground", &still)
                .map(|texture| (texture, [still.width, still.height]))
        });
        let choices = choices(cx.app.flat_mode(&f.front));
        let most = choices[2].cell.size.map(|v| v as f32);
        let does = format!("Preview {} at this size and position. Its offsets stay the same. Right-click for placement rules", p.name);
        let note = if !p.drawn { "The piece is hidden in this state" } else if picture.is_none() { "Only the outline is available" } else { "" };
        let focus = self.focus.take();
        projections(ui, cx.room[1], choices.len(), most, |n, cell, scale| {
            let choice = &choices[n];
            let plate = Plate {
                id: &format!("hud-placement-{n}"),
                tip: Tip::new(choice.name, &does).note(note).key(Bound::Focused("Return")),
                picture,
                nothing: note,
                mark: None,
                selected: choice.selected(cx),
            };
            if cx.focused && focus == Some(n) {
                ui.set_keyboard_focus_here();
            }
            let hit = plate.projected(ui, cell, &choice.project(p), scale, ground);
            if hit.clicked || hit.return_pressed(ui) {
                choice.choose(cx);
            }
            if cx.focused && crate::ui::kit::focus::owns(ui, hit.id) && !crate::ui::interact::text_active(ui) {
                let to = [
                    (Key::LeftArrow, n.checked_sub(1)),
                    (Key::RightArrow, (n + 1 < choices.len()).then_some(n + 1)),
                ].into_iter().find_map(|(key, to)| ui.is_key_pressed(key).then_some(to).flatten());
                if let Some(to) = to {
                    self.focus = Some(to);
                    crate::perf::keep_drawing("focus the HUD placement preview");
                }
            }
            if let Some(_menu) = menu::context(ui, plate.id, &hit)
                && MenuRow::new("hud-show-rules", "Placement rules")
                    .does("Shows how the game places HUD pieces and the evidence for each rule")
                    .mark(self.rules).show(ui)
            {
                self.rules = !self.rules;
            }
        });
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, facts: Option<&Facts>) {
        let ui = cx.ui;
        Area::here(ui, cx.room).scroll(ui, "##hud-placement", |column| {
            let was_open = self.rules;
            if let Some(f) = facts.filter(|f| f.front.is_hud()) {
                match f.piece() {
                    Some(piece) if !piece.drawn && piece.stays.is_some() => column.put(|_| words_in(ui, "This piece has no position in this split")),
                    Some(piece) => {
                        column.put(|_| self.compare(cx, f, piece));
                        if !self.rules {
                            return;
                        }
                        if !was_open {
                            column.scroll_to_next();
                            ui.set_keyboard_focus_here();
                        }
                    }
                    None => column.put(|_| words_in(ui, "Pick a piece to compare its position at different widths")),
                }
            }
            column.put(|_| {
                form::band(ui, "hud-placement-rules", "Placement rules", &RULES.len().to_string(), &mut self.rules);
                if self.rules {
                    for (n, rule) in RULES.iter().enumerate() {
                        let (words, level) = known(rule.proof);
                        let does = format!("{}. {words}. {}", rule.what, rule.cite);
                        Row::new(&format!("hud-rule-{n}"), rule.what).icon(level.icon()).list().note(words).does(&does).show(ui);
                    }
                }
            });
        });
    }
}

/// The real Design panes over the invented map, with one bottom-left piece.
#[cfg(test)]
pub(super) fn with_panel(test: impl FnOnce(&mut crate::headless::Headless, &mut crate::app::App)) {
    use crate::app::frame::{Link, Scope};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    use crate::ui::shell::Place;

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let map = dir.path().join("hudtest.map");
    std::fs::write(&map, hud_edit::fixture::build().0).unwrap();
    let mut app = crate::app::App::new();
    app.set_data_root(dir.path().join("data"));
    app.dispatch(Action::OpenSource(map));
    app.inline(|app| app.dispatch(Action::BrowseTags(Some("hudtest".into()))));
    h.frames(&mut app, 2).unwrap();
    let id = crate::app::tag_api::find_tag(app.shown_tags(), r"nhdt:invented\hud\player").unwrap();
    let address = app.tag_address(id).unwrap();
    app.frame.world_beside = Some(false);
    app.frame.chain.restore(None);
    app.frame.chain.hop(Link { address, lens: "primary".into(), selection: None, scope: Scope::Everywhere });
    app.frame.panes.edit("menus-design").show("placement", Place::Foot);
    h.frames(&mut app, 6).unwrap();
    h.step(&mut app, &Step::Click("hud-piece-bitmap:0".into(), Button::Left)).unwrap();
    test(&mut h, &mut app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{Button, Step};

    #[test]
    fn placement_changes_the_view_but_keeps_the_piece_and_its_offsets() {
        with_panel(|h, app| {
            let key = app.hud.selected.unwrap();
            let front = app.flat_front().unwrap();
            let offsets = app.hud.offset(key);
            let pieces = app.pieces(&front).unwrap();
            let panel = pieces.iter().find(|p| p.id == "bitmap:0").unwrap();
            let [tv, hd, edges, centred] = choices(Mode::Full).map(|c| c.project(panel));
            assert_eq!(tv.piece, panel.at);
            assert_eq!(hd.piece, tv.piece);
            assert_eq!(edges.piece, tv.piece);
            assert_eq!(centred.piece[0] - edges.piece[0], 240.0);
            assert_eq!(centred.piece[0] - centred.frame[0], tv.piece[0] - tv.frame[0]);
            let strip = h.scene.find("win:##hud-placement").unwrap().0;
            let tiles = [0, 1, 2, 3].map(|n| h.scene.find(&format!("###hud-placement-{n}")).unwrap().0);
            for [left, top, right, bottom] in tiles {
                assert_eq!([right - left, bottom - top], [196.0, 100.0]);
                assert_eq!(top, tiles[0][1]);
            }
            assert!(tiles.windows(2).all(|pair| pair[1][0] - pair[0][2] == 8.0));
            let rows = h.scene.items.iter().filter(|item| item.label.contains("###hud-placement-"));
            let failures = crate::ui::kit::audit::check_contained(rows, strip, Some(1));
            assert!(failures.is_empty(), "{failures:?}");
            h.step(app, &Step::Click("###hud-placement-2".into(), Button::Left)).unwrap();
            assert_eq!((app.menus.size, app.shapes.centred), (Size::Wide, false));
            h.step(app, &Step::Key(Key::RightArrow, 1)).unwrap();
            h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
            h.frames(app, 3).unwrap();
            assert_eq!((app.menus.size, app.shapes.centred), (Size::Wide, true));
            let sheet = app.flat_shapes(&front).unwrap();
            let spot = sheet.cells[0].spots.iter().find(|s| s.piece.id == panel.id).unwrap();
            assert_eq!(spot.at(), centred.piece);
            assert_eq!(app.hud.selected, Some(key));
            assert_eq!(app.hud.offset(key), offsets);
            h.step(app, &Step::Click("###hud-placement-0".into(), Button::Left)).unwrap();
            assert!(app.flat_shapes(&front).is_none());
            assert!(h.scene.find("###hud-bitmap:0").is_ok());
        });
    }

    #[test]
    fn the_preview_menu_opens_the_evidence_without_changing_the_view() {
        with_panel(|h, app| {
            let before = (app.menus.size, app.shapes.centred, app.hud.selected);
            assert!(h.scene.find("###hud-placement-rules").is_err());
            h.step(app, &Step::Click("###hud-placement-3".into(), Button::Right)).unwrap();
            h.step(app, &Step::Click("###menu-hud-show-rules".into(), Button::Left)).unwrap();
            h.frames(app, 3).unwrap();
            h.scene.find("###hud-rule-0").unwrap();
            h.step(app, &Step::Click("###hud-placement-rules".into(), Button::Left)).unwrap();
            h.frames(app, 3).unwrap();
            assert!(h.scene.find("###hud-rule-0").is_err());
            assert_eq!(before, (app.menus.size, app.shapes.centred, app.hud.selected));
        });
    }

    #[test]
    fn what_is_only_assumed_is_marked() {
        assert_eq!(known(Proof::Assumed).1, Level::Warning);
        for rule in RULES {
            assert!(!known(rule.proof).0.is_empty() && !rule.cite.is_empty(), "{}", rule.what);
        }
    }
}
