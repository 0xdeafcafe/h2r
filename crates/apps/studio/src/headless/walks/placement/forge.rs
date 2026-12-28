use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;
use scenario_edit::{
    BlockKind,
    geometry::{Vec3, add},
    layers::LayerId,
};
use serde_json::json;

use super::{
    App, Floor, MP, SCRATCH, Walk, aim, close, package_doc, park, picture_bounds, show_marks,
    surface_click, walk,
};
use crate::app::{Doc, forge_variants::Origin};

const BLOCK: BlockKind = BlockKind::StartingLocations;

fn variant(app: &App) -> Result<&crate::app::forge_variants::Open> {
    app.forge_variants
        .open
        .as_ref()
        .context("missing open Forge variant")
}

fn starts(app: &App) -> usize {
    app.session.scenario().map_or(0, |s| s.block(BLOCK).len())
}

fn marker(app: &App, index: usize, wanted: Vec3, ops: usize) -> Result<Vec3> {
    let v = variant(app)?;
    ensure!(
        v.doc.ops.len() == ops,
        "expected {ops} variant operations, got {}",
        v.doc.ops.len()
    );
    ensure!(
        starts(app) == index + 1,
        "the preview has the wrong number of player starts"
    );
    let m = app
        .session
        .markers()
        .iter()
        .find(|m| m.block == BLOCK && m.index == index)
        .context("the Forge spawn is missing from the preview")?;
    ensure!(
        close(m.position, wanted),
        "Forge spawn is at {:?}, expected {wanted:?}",
        m.position
    );
    Ok(m.position)
}

fn enter(w: &mut Walk<'_>) -> Result<()> {
    w.click("##menu-row>###menus-head-3")?;
    w.click("###menu-forge")?;
    ensure!(
        w.app.forge_mode_on() && w.app.front_doc() == Some(Doc::Forge),
        "Level > Forge did not open the editor"
    );
    w.settled()
}

fn clear(w: &mut Walk<'_>, floor: Floor) -> Result<()> {
    // The far point: a piece at the near one, or a metre along from it, has
    // its gizmo over the ground between them.
    surface_click(w, floor.at[1])?;
    ensure!(
        w.app.session.selected().is_none(),
        "blank ground did not clear the Forge selection"
    );
    park(w)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn forge_spawn_variant() -> Result<()> {
    walk("forge-placement", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let start = starts(&w.app);
        let at = floor.at[0];
        let to = add(at, [1., 0., 0.]);
        w.step("before", |w| {
            show_marks(w, LayerId::SpawnPoints, 0)?;
            enter(w)?;
            floor.look(w)?;
            park(w)
        });
        let base_status = format!("{} unchanged", w.app.name_of_map(MP));
        let before = w.last.clone();
        w.step("palette", |w| {
            w.click("##forge-palette-Pane menu")?;
            w.click("###forge-palette-All")?;
            w.click("##forge-palette-search")?;
            w.input(super::Step::Type("Player spawn".into()))?;
            w.click("##marker:spawn")?;
            surface_click(w, at)?;
            w.input(super::Step::Wait(3))?;
            ensure!(
                w.app.front_doc() == Some(Doc::Forge),
                "placing a piece left the Forge variant"
            );
            marker(&w.app, start, at, 1)?;
            w.words("##status-row", &base_status);
            clear(w, floor)
        });
        let placed = w.last.clone();
        w.step("place-picture", |w| {
            let (field, edit) = picture_bounds(w, &[at], 40.)?;
            w.compare(&before, field, edit, true)
        });
        w.step("move-by-keys", |w| {
            surface_click(w, at)?;
            ensure!(
                w.app.session.selected() == Some((BLOCK, start)),
                "the spawn was not selected"
            );
            aim(w, at)?;
            for key in [Key::G, Key::X, Key::Key1, Key::Enter] {
                w.key(key)?;
            }
            marker(&w.app, start, to, 2)?;
            clear(w, floor)
        });
        let finished = w.last.clone();
        w.step("move-picture", |w| {
            let (field, edit) = picture_bounds(w, &[at, to], 35.)?;
            w.compare(&placed, field, edit, true)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            marker(&w.app, start, at, 1)?;
            park(w)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            marker(&w.app, start, to, 2)?;
            park(w)
        });
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            ensure!(!w.app.doc_dirty(Doc::Forge), "the variant remains unsaved");
            ensure!(
                variant(&w.app)?.package() == Some(SCRATCH),
                "Save did not create an item of Unsorted"
            );
            Ok(())
        });
        let saved = variant(&w.app)?;
        let (asset, title) = (saved.asset(), saved.doc.title.clone());
        let Origin::Item {
            path: Some(path), ..
        } = &saved.origin
        else {
            return Err(anyhow!("Save did not write a local variant file"));
        };
        let package =
            package_doc::local_dir(&w.app.data_root(), SCRATCH).map_err(|why| anyhow!("{why}"))?;
        let file = path.strip_prefix(package)?.to_owned();
        w.step("close-variant", |w| {
            w.shortcut(Key::W, false)?;
            ensure!(
                !w.app.forge_mode_on() && starts(&w.app) == start,
                "closing the tab left the Forge preview in the level"
            );
            ensure!(
                !w.app.session.can_redo(),
                "the level can redo a Forge preview step"
            );
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            show_marks(w, LayerId::SpawnPoints, 0)?;
            ensure!(
                starts(&w.app) == start,
                "the Forge item modified the base level"
            );
            enter(w)?;
            w.click("###forge-open")?;
            w.click("##forge-open-search")?;
            w.input(super::Step::Type(title.clone()))?;
            w.click(&format!("###{asset}"))?;
            w.click("###forge-open-ok")?;
            ensure!(
                w.app.forge_mode_on() && variant(&w.app)?.asset() == asset,
                "the saved variant did not take over the preview"
            );
            marker(&w.app, start, to, 2)?;
            floor.look(w)?;
            park(w)
        });
        w.step("retained-picture", |w| {
            let (field, edit) = picture_bounds(w, &[at, to], 35.)?;
            w.compare(&finished, field, edit, false)
        });
        w.step("game", |w| {
            let variant_file = std::path::Path::new("packages").join(SCRATCH).join(&file);
            w.hand_over(SCRATCH, json!({
                "level": MP, "variant": variant_file, "spawn": to,
                "expect": "The Forge session shows the new start at the typed position. Verify it in the Forge budget and inspect it in World.",
                "launch": "Start h2 play with the same disc, --offline, --data pointing to this game folder, --level coagulation --editor --forge and --map-variant pointing to the variant above.",
                "calls": [
                    ["session.wait", {"until": {"phase":"gameplay", "map_ticks":30}, "timeout_ms":120000}],
                    ["forge.things", {}],
                    ["forge.tool", {"tool":"links"}], ["forge.status", {}],
                    ["forge.tool", {"tool":"nav"}], ["forge.status", {}],
                    ["forge.tool", {"tool":"ai"}], ["forge.status", {}],
                    ["forge.tool", {"tool":"objects"}], ["forge.status", {}],
                    ["render.capture", {}]
                ]
            }))
        });
        Ok(())
    })
}
