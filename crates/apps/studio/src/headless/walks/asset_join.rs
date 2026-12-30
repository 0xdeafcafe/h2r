//! A New Asset walk with invented art, a local recipe and a local donor.
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};
use image::{Rgba, RgbaImage};
use map::FourCC;
use map::build::{Block, TagPayload};
use serde_json::{Value, json};
use studio_proto::method as m;

use super::{Step, Walk, walk_bare};

const PACKAGE: &str = "box-car-walk";
const NAME: &str = "box_car";
const LEVEL: &str = "court";
const VEHICLE: &str = r"objects\vehicles\box_car\box_car";
const DONOR: &str = r"vehi:fixtures\donor";
const EFFECT: &str = r"fixtures\dust_puff";
const SOUND: &str = r"fixtures\spring_click";
const AT: [f32; 3] = [1.0, 2.0, 0.0];
const PAPER: Rgba<u8> = Rgba([255; 4]);
const ENAMEL: Rgba<u8> = Rgba([39, 101, 174, 255]);
const TYRE: Rgba<u8> = Rgba([30, 34, 39, 255]);

fn fixture(path: &Path) -> Result<()> {
    let (mut set, shading, _, _) = asset_compile::fixture::vehicle(asset_flow::Drive::Wheels);
    // Keep the walk material available through the fixture's rider globals.
    let globals = set.tag_mut(set.globals).context("the donor level has no globals")?;
    let TagPayload::Built(globals) = &mut globals.payload else {
        return Err(anyhow!("the donor globals are not a built tag"));
    };
    let mut material = Block::zeroed(0xb4);
    material.string_id(0, &shading.material.0);
    globals.fixups.retain(|fix| fix.offset != 0x150);
    globals.block(0x150, 1, material);

    // The effect and sound are empty invented tags for the vehicle's
    // binding slots. The walk checks their links without starting a game.
    for (group, path) in [(FourCC(*b"effe"), EFFECT), (FourCC(*b"snd!"), SOUND)] {
        let def = tags::defs::Defs::builtin().group(group).context("no fixture tag definition")?;
        let tag = tags::defs::to_built(def, &tags::defs::default_record(def), &mut |_| None)
            .map_err(|why| anyhow!("{why}"))?;
        set.add_group(group, None, None);
        set.add_tag(group, path, TagPayload::Built(tag))?;
    }
    let (bytes, _) = set.build()?;
    fs::write(path, bytes)?;
    Ok(())
}

fn fill(image: &mut RgbaImage, [left, top, width, height]: [u32; 4], colour: Rgba<u8>) {
    for y in top..top + height {
        for x in left..left + width {
            image.put_pixel(x, y, colour);
        }
    }
}

fn art(concept: &Path, sheet: &Path) -> Result<()> {
    let mut picture = RgbaImage::from_pixel(160, 96, PAPER);
    fill(&mut picture, [24, 30, 112, 33], ENAMEL);
    fill(&mut picture, [32, 54, 22, 23], TYRE);
    fill(&mut picture, [103, 54, 22, 23], TYRE);
    picture.save(concept)?;

    let mut picture = RgbaImage::from_pixel(288, 180, PAPER);
    // Left, front, top, back. White gutters separate the views.
    for (body, wheels) in [
        ([16, 20, 115, 34], [[27, 42, 24, 24], [95, 42, 24, 24]]),
        ([182, 20, 61, 34], [[178, 42, 8, 24], [239, 42, 8, 24]]),
        ([16, 105, 115, 61], [[27, 100, 24, 8], [95, 163, 24, 8]]),
        ([182, 110, 61, 34], [[178, 132, 8, 24], [239, 132, 8, 24]]),
    ] {
        fill(&mut picture, body, ENAMEL);
        for wheel in wheels {
            fill(&mut picture, wheel, TYRE);
        }
    }
    picture.save(sheet)?;
    Ok(())
}

fn recipe() -> String {
    let mut text = String::from("parts:
  - name: body
    role: body
    pivot: [0, 0, 0.57]
    shapes:
      - {type: box, size: [2.4, 1.26, 0.7], at: [0, 0, 0.57], material: enamel}
");
    for (n, [x, y]) in [[1.0, 0.7], [1.0, -0.7], [-1.0, 0.7], [-1.0, -0.7]].into_iter().enumerate() {
        text.push_str(&format!("  - name: wheel_{n}
    role: wheel
    pivot: [{x}, {y}, 0.25]
    shapes:
      - {{type: box, size: [0.5, 0.16, 0.5], at: [{x}, {y}, 0.25], material: tyre}}
"));
    }
    text
}

fn call(w: &mut Walk<'_>, method: &str, params: Value) -> Result<Value> {
    w.h.api.call(&mut w.app, method, params).map_err(|why| anyhow!("{method}: {}", why.message))
}

fn show(w: &mut Walk<'_>, page: &str) -> Result<Value> {
    let state = call(w, "asset.step", json!({"step": page}))?;
    ensure!(state["step"] == page, "the asset did not open its {page} step");
    Ok(state)
}

fn set(w: &mut Walk<'_>, field: &str, value: Value) -> Result<()> {
    call(w, "asset.set", json!({"field": field, "value": value}))?;
    Ok(())
}

fn source(w: &mut Walk<'_>, level: &Path) -> Result<()> {
    w.app.session.build_scenes = false;
    let opened = call(w, m::SOURCE_OPEN, json!({"path": level}))?;
    // It is read beside the window, so the answer comes before the level.
    w.app.wait_loads();
    let loaded = w.app.loaded_map();
    ensure!(loaded == Some(LEVEL), "the invented level did not open: {opened}, then {loaded:?}");
    Ok(())
}

/// The vehicle's path in the package's own folder.
fn vehicle(w: &Walk<'_>) -> Result<String> {
    let path = w.app.own_path(Some(PACKAGE), VEHICLE).map_err(|why| anyhow!(why))?;
    ensure!(path != VEHICLE && path.ends_with(VEHICLE), "the vehicle is in no folder of its own: {path}");
    Ok(path)
}

fn one_car(w: &mut Walk<'_>, kg: f64) -> Result<()> {
    let rows = call(w, m::SCENARIO_LIST, json!({"block": "vehicles"}))?;
    ensure!(rows.as_array().is_some_and(|rows| rows.len() == 1), "expected one vehicle: {rows}");
    let car = call(w, m::SCENARIO_GET, json!({"block": "vehicles", "index": 0}))?;
    let vehicle = vehicle(w)?;
    ensure!(car["tag"]["name"] == vehicle, "the placement names the wrong vehicle: {car}");
    ensure!(car["position"] == json!(AT), "the car moved from its place: {car}");
    for group in ["vehi", "hlmt", "mode", "coll", "phmo"] {
        let tag = call(w, m::TAG_READ, json!({"tag": format!("{group}:{vehicle}")}))?;
        ensure!(tag["group"] == group && tag["name"] == vehicle, "{group} closure is missing");
        if group == "phmo" {
            let mass = tag["fields"]["rigid_bodies"][0]["mass"].as_f64();
            ensure!(mass.is_some_and(|v| (v - kg).abs() < 0.01), "expected {kg} kg, got {mass:?}");
        }
    }
    Ok(())
}

fn no_car(w: &mut Walk<'_>) -> Result<()> {
    let rows = call(w, m::SCENARIO_LIST, json!({"block": "vehicles"}))?;
    ensure!(rows == json!([]), "one Undo should take the placement away: {rows}");
    let tags = w.app.tags.tags();
    ensure!(!tags.iter().any(|tag| tag.name.ends_with(VEHICLE)), "one Undo should take away the compiled tags");
    Ok(())
}

fn history(w: &mut Walk<'_>, method: &str) -> Result<()> {
    let answer = call(w, method, json!({"doc": "map"}))?;
    ensure!(answer["done"] == true, "{method} did not take a level step: {answer}");
    Ok(())
}

#[test]
fn new_asset_offline_box_car() -> Result<()> {
    walk_bare("new-asset-box-car", |run| {
        let level = run.data.path().join("court.map");
        let concept = run.data.path().join("concept.png");
        let sheet = run.data.path().join("sheet.png");
        let yaml = run.data.path().join("box-car.yaml");
        let effect = run.data.path().join("click.effe.yaml");
        let sound = run.data.path().join("spring.wav");
        fixture(&level)?;
        art(&concept, &sheet)?;
        fs::write(&yaml, recipe())?;
        fs::write(&effect, "fields: {}\n")?;
        let clip = sound_edit::Wave {
            channels: 1,
            rate: 22_050,
            pcm: (0..256).map(|i| (i % 16) * 64).collect(),
        };
        fs::write(&sound, clip.to_wav())?;

        let mut w = run.start(false)?;
        w.step("open-invented-level", |w| {
            call(w, m::PACKAGE_NEW, json!({"id": PACKAGE, "name": "Box Car Walk"}))?;
            call(w, m::PACKAGE_TARGET, json!({"id": PACKAGE}))?;
            call(w, m::PACKAGE_ENABLE, json!({"id": PACKAGE, "on": true}))?;
            source(w, &level)?;
            w.input(Step::Wait(3))
        });
        w.step("file-new-asset", |w| {
            w.click("##menu-row>###menus-head-0")?;
            w.input(Step::Hover("###menu-group-new".into()))?;
            w.click("###menu-new-made")?;
            w.click("##asset-new-name")?;
            w.input(Step::Type(NAME.into()))?;
            w.click("###asset-new-make")?;
            let state = call(w, "asset.state", json!({}))?;
            ensure!(state["name"] == NAME && state["kind"] == "vehicle" && state["package"] == PACKAGE,
                "Make did not open the vehicle: {state}");
            Ok(())
        });
        w.step("concept-and-scale", |w| {
            show(w, "concept")?;
            set(w, "concept.words", json!("A blue box car with four square tyres"))?;
            call(w, "asset.picture.own", json!({"path": concept}))?;
            call(w, "asset.picture.own", json!({"path": sheet, "as": "sheet"}))?;
            let length = 2.4 / asset_flow::doc::UNITS_PER_METRE;
            call(w, "asset.scale", json!({"from": [16, 38], "to": [131, 38], "metres": length}))?;
            let state = call(w, "asset.state", json!({}))?;
            ensure!(state["asset"]["concept"]["sheet"]["views"].as_object().is_some_and(|v| v.len() == 4),
                "the local sheet lost one of its four views");
            Ok(())
        });
        w.step("model-from-local-recipe", |w| {
            show(w, "model")?;
            call(w, "asset.model.build", json!({"asset": NAME, "package": PACKAGE, "source": "recipe", "recipe": yaml}))?;
            w.until("local model recipe", |w| matches!(w.app.asset_model_ai.json()["state"].as_str(), Some("done" | "failed")))?;
            let built = call(w, "asset.model.state", json!({}))?;
            ensure!(built["state"] == "done" && built["source"] == "recipe", "local model build failed: {built}");
            let state = call(w, "asset.state", json!({}))?;
            ensure!(state["model"]["triangles"] == 60, "the tab did not load the five recipe boxes");
            Ok(())
        });
        w.step("materials", |w| {
            let state = show(w, "materials")?;
            for name in ["enamel", "tyre"] {
                ensure!(state["asset"]["materials"][name]["colour"].is_string(), "{name} has no colour atlas");
            }
            set(w, "materials.tyre.look", json!("rubber"))
        });
        w.step("physics-and-seats", |w| {
            show(w, "physics")?;
            set(w, "start", json!({"from": DONOR}))?;
            let guess = call(w, "asset.marks.guess", json!({}))?;
            for name in ["wheel_0", "wheel_1", "wheel_2", "wheel_3", "driver", "balance"] {
                ensure!(guess["marks"].as_array().is_some_and(|marks| marks.iter().any(|m| m == name)),
                    "the car is missing its {name} mark");
            }
            set(w, "physics.marks.driver.what.seat.moves_like", json!("fixture_d"))?;
            set(w, "physics.weight", json!(650.0))
        });
        w.step("damage", |w| {
            show(w, "damage")?;
            set(w, "damage.health", json!(125.0))
        });
        w.step("effect", |w| {
            show(w, "effects")?;
            set(w, "effects.+", json!({"when": "creation", "what": format!("effe:{EFFECT}")}))
        });
        w.step("sound", |w| {
            show(w, "sounds")?;
            set(w, "sounds.+", json!({"when": "suspension", "what": format!("snd!:{SOUND}")}))
        });
        w.step("put-in-level", |w| {
            let state = show(w, "try_it")?;
            ensure!(state["try_off"].is_null(), "Try is off: {}", state["try_off"]);
            call(w, "asset.try", json!({"at": AT}))?;
            one_car(w, 650.0)
        });
        w.step("replace-in-place", |w| {
            // The new source files add tags before the vehicle's normal
            // closure. Its palette slot and placement must survive that.
            call(w, "asset.open", json!({"name": NAME, "package": PACKAGE}))?;
            set(w, "physics.weight", json!(700.0))?;
            call(w, "asset.attachment.file", json!({"step":"effects","when":"creation","path":effect}))?;
            call(w, "asset.attachment.file", json!({"step":"sounds","when":"suspension","path":sound}))?;
            call(w, "asset.try", json!({"at": [9, 9, 9]}))?;
            one_car(w, 700.0)
        });
        w.step("undo-replacement", |w| {
            history(w, m::DOC_UNDO)?;
            one_car(w, 650.0)
        });
        w.step("undo-first-placement", |w| {
            history(w, m::DOC_UNDO)?;
            no_car(w)
        });
        w.step("redo-first-placement", |w| {
            history(w, m::DOC_REDO)?;
            one_car(w, 650.0)
        });
        w.step("redo-replacement", |w| {
            history(w, m::DOC_REDO)?;
            one_car(w, 700.0)
        });
        w.step("save-level", |w| {
            let saved = call(w, m::DOC_SAVE, json!({"doc": "map"}))?;
            ensure!(saved["saved"] == true, "the level did not save: {saved}");
            // What the game does with the package as it starts.
            let found = call(w, m::PACKAGE_CHECK, json!({"id": PACKAGE}))?.to_string();
            ensure!(!found.contains("belongs at"), "the package's own folder is refused: {found}");
            Ok(())
        });
        drop(w);

        let mut w = run.start(false)?;
        w.step("reopen-level-and-asset", |w| {
            source(w, &level)?;
            one_car(w, 700.0)?;
            let state = call(w, "asset.open", json!({"name": NAME, "package": PACKAGE}))?;
            ensure!(state["model"]["triangles"] == 60 && state["asset"]["physics"]["weight"] == 700.0,
                "the reopened asset lost its model or physics");
            let path = vehicle(w)?;
            let vehicle = call(w, m::TAG_READ, json!({"tag": format!("vehi:{path}")}))?;
            ensure!(vehicle.to_string().contains("effects_0") && vehicle.to_string().contains("sounds_0"),
                "the reopened vehicle lost the effect or sound link");
            Ok(())
        });
        Ok(())
    })
}
