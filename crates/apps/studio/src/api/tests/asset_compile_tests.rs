use asset_flow::{Asset, Start};
use content::package::{Kind, MapScope, Maps};

use super::{Api, Temp, app, code, json};
use crate::api::asset_compile::NAME;
use crate::app::package_doc;

#[test]
fn a_vehicle_document_without_a_model_is_refused_before_any_edit() {
    let temp = Temp::new("asset-compile");
    let mut app = app(&temp);
    app.edits_to_target();
    let data = app.data_root();
    let package = app.patch_package(None);
    package_doc::ensure_unsorted(&data).unwrap();
    let asset = Asset::new("fixture_vehicle", asset_flow::Kind::Vehicle, Start::Scratch).unwrap();
    let text = serde_yaml_ng::to_string(&asset).unwrap();
    package_doc::put_item_file(&data, &package, Kind::Data, &asset.file(), Maps::Scope(MapScope::All), &text).unwrap();

    let before = app.tags.undo_len();
    let failure = Api::new().call(&mut app, NAME, json!({"asset": asset.name})).unwrap_err();
    assert_eq!(failure.code, code::REFUSED);
    let report = failure.data.unwrap();
    assert_eq!(report["made"], json!([]));
    assert_eq!(report["borrowed"], json!([]));
    assert_eq!(report["refused"][0]["field"], "model.file");
    assert_eq!(app.tags.undo_len(), before);
}
