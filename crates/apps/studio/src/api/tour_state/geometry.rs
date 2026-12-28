//! A private invented level whose geometry a drawing replay can really cut.

use std::io::Write;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::failed;
use crate::App;
use crate::api::{Api, MethodDef, Reply, def, docs, err};
use crate::app::{Action, bsp_edit::BspAction};

pub(in crate::api) const METHOD: MethodDef = def(
    "tour.geometry",
    "Open the headless geometry test's invented level in an isolated serve process. Prepare a real piece for cutting with the BSP tools. The stand-in is a private map file, with no disc assets or game process.",
    "{}",
    r#"{"file":"string","geometry":"bsp.whole.state"}"#,
    "{}",
);

pub(in crate::api) fn open(api: &mut Api, app: &mut App, params: Value) -> Reply {
    if !api.isolated_serve() {
        return Err(err(
            code::REFUSED,
            "The geometry stand-in requires isolated serve",
        ));
    }
    if !params.as_object().is_some_and(|p| p.is_empty()) {
        return Err(err(
            code::INVALID_PARAMS,
            "tour.geometry takes no parameters",
        ));
    }

    let dir = app.data_root().join("studio-tour-geometry");
    let file = dir.join("geometry-tour.map");
    docs::outside_git(&file)?;
    std::fs::create_dir_all(&dir).map_err(failed)?;
    docs::outside_git(
        &dir.canonicalize()
            .map_err(failed)?
            .join("geometry-tour.map"),
    )?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)
        .and_then(|mut out| out.write_all(&scenario_edit::fixture::fixture_with_textured_level()))
        .map_err(failed)?;
    let path = file
        .to_str()
        .ok_or_else(|| err(code::INVALID_PARAMS, "The stand-in path needs UTF-8"))?;
    api.call(app, m::SOURCE_OPEN, json!({"path": path, "discard": true}))?;
    api.call(
        app,
        m::BSP_MESH_PICK,
        json!({"origin": [1, 1, 5], "dir": [0, 0, -1], "mode": "face"}),
    )?;
    api.call(
        app,
        m::BSP_MESH_SELECT,
        json!({"mode": "face", "all": true}),
    )?;

    // As in the surgery test, grow the piece with collision left alone.
    // The following cut rebuilds the level collision in step.
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    let grown = api.call(
        app,
        m::BSP_MESH_OP,
        json!({"ops": [
            {"op": "inset", "thickness": 1.5},
            {"op": "transform", "matrix": [[1, 0, 0, -1], [0, 1, 0, 0], [0, 0, 1, 0]]},
            {"op": "extrude_faces", "offset": [0, 0, 1]},
            {"op": "select_none"}
        ]}),
    );
    app.dispatch(Action::Bsp(BspAction::KeepCollision(true)));
    grown?;
    api.call(
        app,
        m::BSP_MESH_PICK,
        json!({"origin": [1, 2, 5], "dir": [0, 0, -1], "mode": "face"}),
    )?;
    api.call(app, m::BSP_MESH_SELECT_CONNECTED, json!({}))?;
    let geometry = api.call(app, m::BSP_WHOLE_OPEN, json!({}))?;
    api.call(app, m::WORLD_TOOL, json!({"tool": "geometry"}))?;
    app.bsp.build.piece = true;
    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    Ok(json!({"file": path, "geometry": geometry}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::Temp;

    #[test]
    fn the_private_fixture_has_a_piece_to_cut_and_a_real_checks_receipt() {
        let t = Temp::new("tour-geometry");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let mut api = Api::new();
        assert_eq!(
            api.call(&mut app, METHOD.name, json!({})).unwrap_err().code,
            code::METHOD_NOT_FOUND
        );
        let mut api = Api::isolated();
        let ready = api.call(&mut app, METHOD.name, json!({})).unwrap();
        assert_eq!(ready["geometry"]["selected"], 6);
        assert!(app.bsp.build.piece);
        api.call(
            &mut app,
            m::BSP_MESH_SNIP,
            json!({"to": "structure", "translate": [0, 0, 0.5]}),
        )
        .unwrap();
        let state = api.call(&mut app, m::BSP_WHOLE_STATE, json!({})).unwrap();
        assert_eq!(state["collision"]["state"], "in_step");
        let receipt = app.surgery.last(&app.modeling.session).unwrap();
        assert!(receipt.opening);
        assert!(receipt.faces.len() >= 6);
    }
}
