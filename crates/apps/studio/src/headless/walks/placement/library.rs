//! The Library, the Place pane and the picture share one placement.
use super::*;
use crate::app::world_tool::PickFrom;

fn field(w: &mut Walk<'_>, id: &str, value: &str) -> Result<()> {
    let press = format!("##place-{id}-press");
    w.reveal("##place-pane", &press)?;
    w.click(&format!("##place-pane>{press}"))?;
    w.input(Step::Type(value.into()))?;
    w.key(Key::Enter)?;
    w.input(Step::Wait(2))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn turn_a_library_piece() -> Result<()> {
    walk("place-library", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let block = BlockKind::Scenery;
        let level = w.app.session.scenario().context("missing level")?;
        let first = level.block(block).len();
        let original: Vec<_> = (0..first).map(|i| level.block(block).entry(i).unwrap().to_vec()).collect();
        let mut asset = String::new();
        w.step("piece", |w| {
            floor.look(w)?;
            w.click("strip-world>##place")?;
            w.until("Library pieces", |w| w.app.palettes.held().is_some())?;
            let all = w.app.palettes.held().context("no pieces")?;
            let (entry, group) = all.entries.iter().find_map(|e| {
                let level_palettes::Place::Palette(group) = e.place else { return None };
                (e.id().starts_with("tag:scen:") && e.maps.iter().any(|m| m.eq_ignore_ascii_case(MP)))
                    .then_some((e, group.key()))
            }).context("no scenery card for this level")?;
            asset = entry.id();
            w.click("pane-world-library>##library-pieces-find")?;
            w.input(Step::Type(entry.own_name().to_owned()))?;
            for id in [format!("###{group}"), format!("###{group}-{asset}")] {
                w.reveal("##library-pieces-list", &id)?;
                w.click(&format!("##library-pieces-list>{id}"))?;
            }
            ensure!(w.app.world.piece.as_deref() == Some(asset.as_str()));
            field(w, "slope", "40")?;
            field(w, "sink", "0.10")?;
            field(w, "size-high", "1.25")?;
            field(w, "size-low", "1.25")?;
            let options = w.app.tool_options;
            ensure!(options.snap_normal && options.lean == 0.4 && options.sink == 0.1);
            ensure!(options.piece_size == [1.25; 2]);
            ensure!(!w.app.doc_dirty(Doc::Map), "picking a piece already edited the level");
            Ok(())
        });
        let check = |app: &App, count: usize| -> Result<()> {
            let s = app.session.scenario().context("missing level")?;
            ensure!(s.block(block).len() == first + count);
            for (i, old) in original.iter().enumerate() {
                ensure!(s.block(block).entry(i) == Some(old.as_slice()), "changed scenery {i}");
            }
            for i in 0..count {
                let m = app.session.markers().iter().find(|m| m.block == block && m.index == first + i)
                    .context("missing scenery marker")?;
                let [x, y, z] = floor.at[i];
                let want = [x, y, if i == 0 { z - 0.1 } else { z }];
                ensure!(close(m.position, want) && (m.position[2] - want[2]).abs() < 0.04, "expected {want:?}, got {:?}", m.position);
                ensure!(m.scale == 1.25, "wrong size {}", m.scale);
                let angle = m.axes[0][1].atan2(m.axes[0][0]).to_degrees();
                ensure!((angle - if i == 0 { 45.0 } else { 0.0 }).abs() < 1.1, "wrong turn {angle}");
            }
            Ok(())
        };
        w.step("drag-turn", |w| {
            aim(w, floor.at[0])?;
            let [x, y] = w.project(floor.at[0])?;
            w.input(Step::Down)?;
            w.input(Step::Move(point([x + 45.0, y])))?;
            check(&w.app, 0)?;
            w.input(Step::Up)?;
            check(&w.app, 1)
        });
        w.step("undo-redo", |w| {
            w.shortcut(Key::Z, false)?;
            check(&w.app, 0)?;
            w.shortcut(Key::Z, true)?;
            check(&w.app, 1)
        });
        w.step("keep-height", |w| {
            w.h.hold(Key::ModShift, true);
            surface_click(w, floor.at[1])?;
            w.h.hold(Key::ModShift, false);
            w.key(Key::Escape)?;
            check(&w.app, 2)?;
            save_level(w, MP)
        });
        drop(w);
        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            check(&w.app, 2)?;
            floor.look(w)
        });
        w.step("game", |w| hand_level(w, MP, floor, json!({
            "tag": asset, "rows": [first, first + 1], "scale": 1.25, "yaw": [45, 0],
        }), "Check the first piece turns and sinks, the second keeps its height, and both are the chosen size."));
        Ok(())
    })
}

/// Pick from: each piece after the one picked is it or one like it, the one
/// picked is kept, and This piece only brings it back.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn pick_from_pieces_like_it() -> Result<()> {
    walk("place-pick-from", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let scenery = |app: &App| app.session.scenario().map_or(0, |s| s.block(BlockKind::Scenery).len());
        let first = scenery(&w.app);
        let mut asset = String::new();
        let mut pool = Vec::new();
        w.step("piece", |w| {
            floor.look(w)?;
            w.click("strip-world>##place")?;
            w.until("Library pieces", |w| w.app.palettes.held().is_some())?;
            let all = w.app.palettes.held().context("no pieces")?;
            let here = |id: &str| all.get(id).is_some_and(|e| e.maps.iter().any(|m| m.eq_ignore_ascii_case(MP)));
            let known: Vec<String> = all.entries.iter().map(level_palettes::Entry::id)
                .filter(|id| id.starts_with("tag:scen:")).collect();
            asset = known.into_iter().find(|id| {
                w.app.world.piece = Some(id.clone());
                pool = w.app.pick_pool(PickFrom::Alike);
                pool.len() > 1 && pool.iter().all(|p| p.starts_with("tag:scen:") && here(p))
            }).context("no scenery has any like it")?;
            w.input(Step::Wait(3))
        });
        w.step("those-like-it", |w| {
            w.reveal("##place-pane", "###place-pick-from")?;
            w.click("##place-pane>###place-pick-from")?;
            w.click("###menu-place-pick-from-1")?;
            ensure!(w.app.world.pick_from == PickFrom::Alike);
            ensure!(w.app.world.piece.as_deref() == Some(asset.as_str()), "the first is the one picked");
            aim(w, floor.at[0])?;
            w.settled()
        });
        w.step("two", |w| {
            for (n, at) in floor.at.into_iter().enumerate() {
                surface_click(w, at)?;
                ensure!(scenery(&w.app) == first + n + 1, "press {n} laid no scenery");
                let next = w.app.world.piece.clone().context("nothing is in hand")?;
                ensure!(pool.contains(&next), "{next} is not like {asset}");
                ensure!(w.app.piece_picked() == Some(asset.as_str()), "the piece picked was lost");
            }
            w.shortcut(Key::Z, false)?;
            ensure!(scenery(&w.app) == first + 1, "Undo took more than one piece");
            w.shortcut(Key::Z, true)?;
            ensure!(scenery(&w.app) == first + 2, "Redo did not bring it back");
            Ok(())
        });
        w.step("this-piece-only", |w| {
            w.reveal("##place-pane", "###place-pick-from")?;
            w.click("##place-pane>###place-pick-from")?;
            w.click("###menu-place-pick-from-0")?;
            ensure!(w.app.world.piece.as_deref() == Some(asset.as_str()), "the piece picked did not come back");
            w.key(Key::Escape)?;
            save_level(w, MP)
        });
        drop(w);
        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            ensure!(scenery(&w.app) == first + 2, "the pieces were not kept");
            floor.look(w)
        });
        Ok(())
    })
}
