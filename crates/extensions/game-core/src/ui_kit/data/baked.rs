//! The docs baked into the build: `RETAIL_SAMPLES`, the retail screens'
//! sample states (`content/ui/retail-samples/`,
//! `ui_kit::preview::retail_sample`), sorted by stem. The build script lists
//! the folder (`build.rs`, `ui_docs`), so a new file is baked in without an
//! edit here. Our screens, `design.yaml` and the settings pages are not
//! baked: they come from the `ui` package (`super::docs`).

include!(concat!(env!("OUT_DIR"), "/ui_baked.rs"));
