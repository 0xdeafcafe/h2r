//! Exercise the real Library controls and the same arrangement the socket asks for.
use super::{Button, Headless, ONE_CONTEXT, Step, tagdata_1::find_tag};
use crate::app::{Action, App, frame::LibraryScope, shell::Page, shell_tests::Temp, world_tool::WorldTool};
use anyhow::{Result, anyhow, ensure};
use serde_json::json;

const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1000.0, 700.0]];

fn row(h: &Headless, name: &str) -> Result<String> {
    let prefix = format!("{name}###library-object-");
    h.scene.items.iter().find(|i| i.label.starts_with(&prefix))
        .map(|i| i.label.clone()).ok_or_else(|| anyhow!("No visible Objects row named {name}"))
}

fn click(h: &mut Headless, app: &mut App, label: &str) -> Result<()> {
    h.step(app, &Step::Click(label.into(), Button::Left))
}

#[test]
fn objects_search_preserves_folds_and_place_keeps_the_level() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return Ok(()) };
        let temp = Temp::new("objects-in-level");
        let mut app = super::frame_sidebar_shots::opened_level(&temp);
        app.wait_loads();
        // The fixture starts with a full palette and growth turned off.
        app.session.set_allow_growth(true);
        app.sync_tags();
        let address = app.tag_address(crate::app::tag_tests::weap_id()).unwrap().to_string();
        app.library_objects(None, true).map_err(|why| anyhow!(why))?;
        app.show_library(Some(LibraryScope::Scenario));
        h.frames(&mut app, 4)?;
        if h.scene.find("###library-side-1").is_err() {
            let more = if h.scene.find("###library-side-2").is_ok() { "##library-filter" } else { "###library-side" };
            click(&mut h, &mut app, more)?;
        }
        click(&mut h, &mut app, "###library-side-1")?;
        ensure!(app.frame.tags_home.objects);
        ensure!(row(&h, "Recent").is_err());
        let weapons = row(&h, "Weapons")?;
        click(&mut h, &mut app, &weapons)?;
        let blaster = row(&h, "Blaster")?;
        ensure!(row(&h, "Weapon").is_err());
        click(&mut h, &mut app, "##library-text-here")?;
        h.step(&mut app, &Step::Type("blaster".into()))?;
        h.frames(&mut app, 2)?;
        ensure!(h.studio.library.shown() == [address.clone()]);
        row(&h, "Weapon")?;
        click(&mut h, &mut app, "##library-text-here-clear")?;
        ensure!(row(&h, "Weapon").is_err());
        click(&mut h, &mut app, &blaster)?;
        row(&h, "Weapon")?;
        ensure!(app.front_page() == Page::World);
        ensure!(app.frame.tags_home.recent_objects.is_empty());
        h.step(&mut app, &Step::Click(blaster.clone(), Button::Right))?;
        for action in ["open", "place", "copy", "uses", "add"] {
            h.scene.find(&format!("###menu-library-object-{action}"))?;
        }
        click(&mut h, &mut app, "###menu-library-object-place")?;
        ensure!(app.world_tool() == WorldTool::Place);
        ensure!(app.world.piece.as_ref() == Some(&address));
        ensure!(app.front_page() == Page::World);
        row(&h, "Weapon")?;
        h.step(&mut app, &Step::Click(blaster, Button::Right))?;
        click(&mut h, &mut app, "###menu-library-object-open")?;
        h.frames(&mut app, 3)?;
        ensure!(app.frame.tags_home.recent_objects == [address.clone()]);
        ensure!(app.frame.chain.current().is_some_and(|link| link.address.to_string() == address));
        row(&h, "Recent")?;
    }
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn library_objects_on_the_disc() -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let disc = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let out = std::env::var_os("RUSH_KEEP").map(std::path::PathBuf::from)
        .unwrap_or_else(super::frame_shots::out_dir).join("objects");
    std::fs::create_dir_all(&out)?;
    for (level, group, leaf) in
        [("lockout", *b"weap", "sniper_rifle"), ("coagulation", *b"vehi", "warthog"), ("05a_deltaapproach", *b"bipd", "elite")]
    {
        let temp = Temp::new(&format!("objects-{level}"));
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        // Keep scene loading enabled: the open level is the drop destination.
        app.dispatch(Action::OpenSource(disc.clone()));
        app.dispatch(Action::SelectMap(level.into()));
        app.wait_loads();
        app.sync_tags();
        app.open_world().map_err(|why| anyhow!(why))?;
        let id = find_tag(&app, group, leaf).ok_or_else(|| anyhow!("missing {leaf} on {level}"))?;
        let address = app.tag_address(id).unwrap().to_string();
        let mut api = crate::api::Api::new();
        for [w, h] in SIZES {
            let mut view = Headless::new([w, h], 1.0)?;
            view.frames(&mut app, 2)?;
            api.call(
                &mut app,
                "chain.layout",
                json!({"library":{"open":true, "scope":"scenario", "width":240}, "tags":{"group_by":"objects"}}),
            ).map_err(|e| anyhow!("{e}"))?;
            let object = api.call(
                &mut app,
                "library.object",
                json!({"scope":"scenario", "address":address, "show":true}),
            ).map_err(|e| anyhow!("{e}"))?;
            ensure!(!object["parts"].as_array().unwrap().is_empty(), "no parts for {address}");
            view.frames(&mut app, 6)?;
            ensure!(view.studio.library.is_open(&format!("object:{address}")), "owner is closed");
            ensure!(app.front_page() == Page::World);
            let owner = row(&view, object["name"].as_str().unwrap())?;
            let take = |state: &str| out.join(format!("{leaf}-{state}-{w}x{h}.png"));
            view.step(&mut app, &Step::Hover(owner.clone()))?;
            view.screenshot(&mut app, 5, &take("hover"))?;
            ensure!(view.studio.map_list.held("library:objects:preview").is_some(), "no cutout for {leaf}");
            view.step(&mut app, &Step::Down)?;
            view.step(&mut app, &Step::Move(format!("{},{}", w * 0.53, h * 0.53)))?;
            view.screenshot(&mut app, 3, &take("drag"))?;
            // End over the source, without placing anything in this capture.
            view.step(&mut app, &Step::Move(owner.clone()))?;
            view.step(&mut app, &Step::Up)?;
            view.step(&mut app, &Step::Click(owner, Button::Right))?;
            view.scene.find("###menu-library-object-place")?;
            view.screenshot(&mut app, 3, &take("actions"))?;
            view.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1))?;
            click(&mut view, &mut app, "##library-more")?;
            view.scene.find("###menu-library-objects-all")?;
            view.screenshot(&mut app, 3, &take("scope"))?;
            view.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1))?;
            click(&mut view, &mut app, "##library-text-here")?;
            view.step(&mut app, &Step::Type(leaf.replace('_', " ")))?;
            view.screenshot(&mut app, 4, &take("search"))?;
            ensure!(view.studio.library.shown().contains(&address));
            click(&mut view, &mut app, "##library-text-here-clear")?;
            view.screenshot(&mut app, 3, &take("open"))?;
        }
    }
    Ok(())
}
