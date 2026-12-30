//! `codex.*`, `asset.*` (New asset) and the `codex` row of `ai.providers`
//! over a fake `codex` script and the fake image source: no test runs a
//! real Codex, reads its credentials or opens a browser.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::app::new_asset::keep_words;
use crate::codex_link::tests::{SIGNED_IN, SIGNED_OUT, fake_codex};
use crate::imagegen::fake::FakeSource;
use crate::imagegen::{GenError, GenRequest, Generated, ImageSource};

const WAIT: Duration = Duration::from_secs(20);

/// A source that says it is Codex and never runs: a test that reaches it
/// asked Codex for a picture it should have been refused.
struct StubCodex(Arc<Mutex<usize>>);

impl ImageSource for StubCodex {
    fn name(&self) -> &'static str {
        "codex"
    }

    fn generate(&self, _: &GenRequest) -> Result<Generated, GenError> {
        *self.0.lock().unwrap() += 1;
        Err(GenError::Failed("the stub does not draw".into()))
    }
}

pub(super) fn link(app: &mut App, t: &Temp, status: &str) {
    let bin = t.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    app.codex.set_program(fake_codex(&bin, status));
}

fn start(t: &Temp) -> (Api, App, Arc<Mutex<Vec<GenRequest>>>) {
    let mut app = app(t);
    let api = Api::new();
    link(&mut app, t, SIGNED_IN);
    let source = FakeSource::new();
    let requests = Arc::clone(&source.requests);
    app.imagegen.set_source(Arc::new(source));
    app.imagegen.set_root(t.path("imagegen"));
    import_tests::package(&t.path("data/packages/mine"), "mine");
    (api, app, requests)
}

fn refusal(r: Reply) -> (i64, String, String) {
    match r {
        Ok(v) => panic!("expected a refusal, got {v}"),
        Err(e) => {
            let name = e.data.as_ref().and_then(|d| d["error"].as_str()).unwrap_or("").to_owned();
            (e.code, name, e.message)
        }
    }
}

#[test]
fn codex_status_says_installed_signed_in_and_the_account() {
    let t = Temp::new("codex-status");
    let mut app = app(&t);
    let mut api = Api::new();
    // Under test the program is one that is not there.
    let none = call(&mut api, &mut app, "codex.status", json!({}));
    assert_eq!(none["installed"], false);
    assert_eq!(none["ready"], false);
    assert!(none["fix"].as_str().unwrap().contains("npm install -g @openai/codex"));

    link(&mut app, &t, SIGNED_IN);
    let st = call(&mut api, &mut app, "codex.status", json!({"refresh": true}));
    assert_eq!(st["installed"], true);
    assert_eq!(st["version"], "codex-cli 9.9.9");
    assert_eq!(st["signed_in"], true);
    assert_eq!(st["account"]["kind"], "chatgpt");
    assert_eq!(st["account"]["label"], "ChatGPT");
    assert_eq!(st["ready"], true);
    assert!(st["fix"].is_null());
    assert_eq!(st["model"]["from"], "default");

    link(&mut app, &t, SIGNED_OUT);
    let out = call(&mut api, &mut app, "codex.status", json!({}));
    assert_eq!(out["installed"], true);
    assert_eq!(out["signed_in"], false);
    assert!(out["account"].is_null());
    assert!(out["fix"].as_str().unwrap().contains("Sign in"));
}

#[test]
fn the_model_is_saved_in_studio_settings_and_never_env_only() {
    let t = Temp::new("codex-model");
    let mut app = app(&t);
    let mut api = Api::new();
    link(&mut app, &t, SIGNED_IN);
    let st = call(&mut api, &mut app, "codex.model", json!({"model": "gpt-6.2-astra"}));
    assert_eq!(st["model"]["chosen"], "gpt-6.2-astra");
    assert_eq!(st["model"]["from"], "settings");
    let file = t.path("data/studio/codex.json");
    assert!(std::fs::read_to_string(&file).unwrap().contains("gpt-6.2-astra"));
    // The picture source reads the link: a new link over the same file has it.
    let again = crate::codex_link::CodexLink::default();
    again.use_settings(file);
    assert_eq!(again.model().as_deref(), Some("gpt-6.2-astra"));
    // Codex's own default again.
    let st = call(&mut api, &mut app, "codex.model", json!({"model": ""}));
    assert_eq!(st["model"]["from"], "default");
    let bad = api.call(&mut app, "codex.model", json!({"model": "--dangerously-bypass"}));
    assert_eq!(refusal(bad).0, code::INVALID_PARAMS);
}

#[test]
fn sign_in_and_out_say_what_is_missing_and_are_the_owners() {
    let t = Temp::new("codex-sign");
    let mut app = app(&t);
    let mut api = Api::new();
    // No Codex: the refusal names the fix.
    let (c, name, why) = refusal(api.call(&mut app, "codex.sign_in", json!({})));
    assert_eq!((c, name.as_str()), (code::REFUSED, "codex.missing"));
    assert!(why.contains("npm install -g @openai/codex"), "{why}");
    assert_eq!(refusal(api.call(&mut app, "codex.sign_out", json!({}))).1, "codex.missing");

    link(&mut app, &t, SIGNED_OUT);
    let started = call(&mut api, &mut app, "codex.sign_in", json!({}));
    assert_eq!(started["started"], true);
    let out = call(&mut api, &mut app, "codex.sign_out", json!({}));
    assert_eq!(out["installed"], true);

    // The assistant stages work and never changes the owner's account.
    for method in ["codex.sign_in", "codex.sign_out", "asset.new.keep"] {
        assert!(crate::api::scope::chat_refusal(method).is_some(), "{method}");
    }
}

#[test]
fn ai_providers_lists_codex_with_its_state_and_it_can_make_a_job() {
    let t = Temp::new("codex-provider");
    let mut app = app(&t);
    let mut api = Api::new();
    app.ai.set_root(t.path("data/ai"));
    app.ai.set_keys(Arc::new(crate::ai::keys::MemKeys::default()));
    link(&mut app, &t, SIGNED_IN);
    let listed = call(&mut api, &mut app, "ai.providers", Value::Null);
    let row = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "codex")
        .expect("codex is listed");
    assert_eq!(row["kinds"], json!(["image"]));
    assert_eq!(row["privacy"], "cloud");
    assert_eq!(row["state"]["signed_in"], true);
    assert_eq!(row["state"]["account"]["kind"], "chatgpt");

    // Asking for it puts it in the hub; the fake `codex exec` makes the file.
    let made = call(
        &mut api,
        &mut app,
        "ai.generate",
        json!({"kind": "image", "provider": "codex", "prompt": "a round blue badge"}),
    );
    assert!(app.ai.wait(made["id"].as_u64().unwrap(), WAIT));
    let job = call(&mut api, &mut app, "ai.job", json!({"id": made["id"]}));
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["provider"], "codex");
    // Still one `codex` row, and no credential anywhere in the answer.
    let listed = call(&mut api, &mut app, "ai.providers", Value::Null);
    assert_eq!(listed["providers"].as_array().unwrap().iter().filter(|p| p["id"] == "codex").count(), 1);
    assert!(!listed.to_string().to_ascii_lowercase().contains("token"));
}

#[test]
fn a_tiny_test_picture_goes_through_the_image_source() {
    let t = Temp::new("codex-test");
    let (mut api, mut app, requests) = start(&t);
    let r = call(&mut api, &mut app, "codex.test", json!({}));
    let id = r["id"].as_u64().unwrap();
    assert!(app.imagegen.wait(id, WAIT));
    let st = call(&mut api, &mut app, "codex.status", json!({}));
    assert_eq!(st["test"]["id"], id);
    assert_eq!(st["test"]["state"], "done", "{st}");
    assert_eq!(requests.lock().unwrap()[0].size, Some((64, 64)));
}

#[test]
fn a_codex_that_is_missing_or_signed_out_is_refused_with_the_fix_before_any_job() {
    let t = Temp::new("codex-refuse");
    let mut app = app(&t);
    let mut api = Api::new();
    let ran = Arc::new(Mutex::new(0));
    app.imagegen.set_source(Arc::new(StubCodex(Arc::clone(&ran))));
    app.imagegen.set_root(t.path("imagegen"));
    let ask = json!({"kind": "icon", "prompt": "a round blue badge"});

    let (c, name, why) = refusal(api.call(&mut app, "asset.new", ask.clone()));
    assert_eq!((c, name.as_str()), (code::REFUSED, "codex.missing"));
    assert!(why.contains("not installed"), "{why}");

    link(&mut app, &t, SIGNED_OUT);
    let (c, name, why) = refusal(api.call(&mut app, "asset.new", ask.clone()));
    assert_eq!((c, name.as_str()), (code::REFUSED, "codex.signed_out"));
    assert!(why.contains("Sign in"), "{why}");
    assert_eq!(refusal(api.call(&mut app, "codex.test", json!({}))).1, "codex.signed_out");
    assert_eq!(*ran.lock().unwrap(), 0, "no job was started");

    link(&mut app, &t, SIGNED_IN);
    let ok = call(&mut api, &mut app, "asset.new", ask);
    assert!(app.imagegen.wait(ok["id"].as_u64().unwrap(), WAIT));
    assert_eq!(*ran.lock().unwrap(), 1, "signed in, the source ran");
}

#[test]
fn asset_model_refuses_missing_or_marked_inputs_before_starting_a_writer() {
    let t = Temp::new("asset-model-inputs");
    let (mut api, mut app, requests) = start(&t);
    let ask = json!({"asset":"block", "package":"mine", "source":"codex"});
    let refused = |api: &mut Api, app: &mut App| {
        let (code, _, why) = refusal(api.call(app, "asset.model.build", ask.clone()));
        assert_eq!(code, code::REFUSED);
        assert_eq!(call(api, app, "asset.model.state", json!({}))["state"], "idle");
        why
    };
    assert!(refused(&mut api, &mut app).contains("Save block"));
    let dir = t.path("data/packages/mine/assets/block");
    std::fs::create_dir_all(&dir).unwrap();
    let mut asset = ::asset_flow::Asset::new("block", ::asset_flow::Kind::Weapon, ::asset_flow::Start::Scratch).unwrap();
    let save = |asset: &::asset_flow::Asset| std::fs::write(dir.join("asset.yaml"), serde_yaml_ng::to_string(asset).unwrap()).unwrap();
    save(&asset);
    assert!(refused(&mut api, &mut app).contains("sheet"));
    asset.concept.sheet = Some(::asset_flow::Sheet {
        picture: "assets/block/sheet.png".into(), views: Default::default(), scale: 1.0,
    });
    save(&asset);
    std::fs::write(dir.join("sheet.png"), bitmap_edit::encode_png(1, 1, &[120, 40, 30, 255]).unwrap()).unwrap();
    std::fs::write(dir.join("sheet.provenance.json"), r#"{"made_from_halo_picture":true}"#).unwrap();
    let why = refused(&mut api, &mut app);
    assert!(why.starts_with("ai.disc_upload") && why.contains("assets/block/sheet.png uses pictures of the game"), "{why}");
    assert!(requests.lock().unwrap().is_empty());
}

#[test]
fn asset_kinds_lists_what_is_made_and_what_is_not() {
    let t = Temp::new("asset-kinds");
    let (mut api, mut app, _) = start(&t);
    let k = call(&mut api, &mut app, "asset.kinds", json!({}));
    let ids: Vec<&str> = k["kinds"].as_array().unwrap().iter().map(|k| k["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["texture", "icon", "decal", "sprite"]);
    assert_eq!(k["kinds"][1]["size"], json!([256, 256]));
    assert_eq!(k["not_made"][0]["kind"], "model");
    assert_eq!(k["source"], "fake");
    assert_eq!(k["packages"], json!(["mine"]));
}

#[test]
fn a_new_icon_is_made_at_its_size_previewed_and_kept_in_the_package() {
    let t = Temp::new("asset-keep");
    let (mut api, mut app, requests) = start(&t);
    let started = call(&mut api, &mut app, "asset.new", json!({"kind": "icon", "prompt": "a round blue badge"}));
    let id = started["id"].as_u64().unwrap();
    assert_eq!(started["name"], "a_round_blue_badge");
    assert_eq!(started["tag"], "ui\\icons\\a_round_blue_badge");
    assert_eq!(started["package"], Value::Null, "no edit target yet");
    assert!(app.imagegen.wait(id, WAIT));

    let done = call(&mut api, &mut app, "asset.new.result", json!({}));
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["size"], json!([256, 256]));
    assert!(std::path::Path::new(done["path"].as_str().unwrap()).is_file());

    // The generator is told the kind, the words and a clear background, and
    // is given no picture.
    let sent = requests.lock().unwrap()[0].clone();
    assert!(sent.references.is_empty());
    assert_eq!(sent.size, Some((256, 256)));
    assert!(sent.prompt.contains("icon") && sent.prompt.contains("a round blue badge"), "{}", sent.prompt);
    assert!(sent.prompt.contains("transparent background"), "{}", sent.prompt);

    // With no package and no edit target, Keep goes to Unsorted (`scratch`).
    let loose = call(&mut api, &mut app, "asset.new.keep", json!({"tag": "ui\\icons\\loose_badge"}));
    assert_eq!(loose["package"], "scratch", "{loose}");
    assert!(t.path("data/packages/scratch/package.toml").is_file());

    let kept = call(&mut api, &mut app, "asset.new.keep", json!({"package": "mine"}));
    assert_eq!(kept["tag"], "tag:bitm:halo2\\user\\mine-00000001\\ui\\icons\\a_round_blue_badge");
    assert_eq!((kept["width"].clone(), kept["height"].clone()), (json!(256), json!(256)));
    let prov = std::fs::read_to_string(kept["provenance"].as_str().unwrap()).unwrap();
    assert!(prov.contains("a round blue badge"), "{prov}");
    assert!(prov.contains("No picture of the game was sent"), "{prov}");
    assert!(t.path("data/packages/mine").is_dir());
    let again = call(&mut api, &mut app, "asset.new.result", json!({"id": id}));
    assert_eq!(again["kept"]["package"], "mine");
}

#[test]
fn a_texture_is_opaque_and_a_name_and_size_can_be_given() {
    let t = Temp::new("asset-texture");
    let (mut api, mut app, requests) = start(&t);
    let r = call(
        &mut api,
        &mut app,
        "asset.new",
        json!({"kind": "texture", "prompt": "rusty metal plates", "name": "rust-plate", "size": [128, 128]}),
    );
    assert_eq!(r["tag"], "textures\\rust-plate");
    assert!(app.imagegen.wait(r["id"].as_u64().unwrap(), WAIT));
    let sent = requests.lock().unwrap()[0].clone();
    assert!(!sent.prompt.contains("transparent background"), "{}", sent.prompt);
    assert!(sent.prompt.contains("tileable"));
    assert_eq!(sent.size, Some((128, 128)));
}

#[test]
fn bad_asks_are_named() {
    let t = Temp::new("asset-bad");
    let (mut api, mut app, _) = start(&t);
    for params in [
        json!({"kind": "model", "prompt": "a crate"}),
        json!({"kind": "icon", "prompt": "  "}),
        json!({"kind": "icon", "prompt": "x", "name": "not a name"}),
        json!({"kind": "icon", "prompt": "x", "size": [0, 4]}),
        json!({"kind": "icon", "prompt": "x", "size": [8]}),
    ] {
        let r = api.call(&mut app, "asset.new", params.clone());
        assert_eq!(refusal(r).0, code::INVALID_PARAMS, "{params}");
    }
    let r = api.call(&mut app, "asset.new.result", json!({"id": 99}));
    assert_eq!(refusal(r).0, code::INVALID_PARAMS);
}

#[test]
fn a_failed_picture_carries_why_and_the_fix() {
    let t = Temp::new("asset-failed");
    let mut app = app(&t);
    let mut api = Api::new();
    link(&mut app, &t, SIGNED_IN);
    app.imagegen
        .set_source(Arc::new(FakeSource::failing(GenError::Quota("out of allowance".into()))));
    app.imagegen.set_root(t.path("imagegen"));
    let r = call(&mut api, &mut app, "asset.new", json!({"kind": "decal", "prompt": "a scorch mark"}));
    assert!(app.imagegen.wait(r["id"].as_u64().unwrap(), WAIT));
    let done = call(&mut api, &mut app, "asset.new.result", json!({}));
    assert_eq!(done["state"], "failed");
    assert_eq!(done["error"], "quota");
    assert!(done["fix"].as_str().unwrap().contains("allowance"));
    // Nothing to keep.
    let k = api.call(&mut app, "asset.new.keep", json!({"package": "mine"}));
    assert_eq!(refusal(k).0, code::REFUSED);
}

/// `asset.new.open` fills the New picture window and shows it,
/// `asset.new.close` hides it and the fields stay; a wrong kind or size is
/// refused.
#[test]
fn the_new_picture_window_opens_and_closes_by_method() {
    let t = Temp::new("new-picture-window");
    let (mut api, mut app, _) = start(&t);
    assert!(!app.new_asset.form.open);
    let v = call(&mut api, &mut app, "asset.new.open", json!({"kind": "icon", "prompt": "a round blue badge", "scale": "large"}));
    assert_eq!((v["open"].clone(), v["kind"].clone(), v["scale"].clone()), (json!(true), json!("icon"), json!("large")));
    assert!(app.new_asset.form.open);
    assert_eq!(app.new_asset.form.scale, 1);
    let v = call(&mut api, &mut app, "asset.new.close", json!({}));
    assert_eq!((v["open"].clone(), v["prompt"].clone()), (json!(false), json!("a round blue badge")));
    assert!(!app.new_asset.form.open);
    assert_eq!(refusal(api.call(&mut app, "asset.new.open", json!({"kind": "model"}))).0, code::INVALID_PARAMS);
    assert_eq!(refusal(api.call(&mut app, "asset.new.open", json!({"scale": "huge"}))).0, code::INVALID_PARAMS);
    assert_eq!(refusal(api.call(&mut app, "asset.new.open", json!({"brief": "nothere"}))).0, code::INVALID_PARAMS);
}

#[test]
fn a_keep_is_checked_before_it_is_tried() {
    use crate::app::new_asset::{Made, check_target};

    let t = Temp::new("asset-check");
    let (mut api, mut app, _) = start(&t);
    let data = app.data_root();
    let free = check_target(&data, "mine", Made::Bitmap, "ui/icons/badge").unwrap();
    assert_eq!((free.tag.as_str(), free.file.as_str()), (r"bitm ui\icons\badge", "bitmaps/badge.png"));
    assert!(check_target(&data, "gone", Made::Bitmap, r"ui\icons\badge").unwrap_err().contains("no package"));
    assert!(check_target(&data, "mine", Made::Bitmap, r"..\badge").unwrap_err().contains("tag path"));

    let ask = json!({"kind": "icon", "prompt": "a round blue badge", "name": "badge", "package": "mine"});
    let made = call(&mut api, &mut app, "asset.new", ask.clone());
    assert!(app.imagegen.wait(made["id"].as_u64().unwrap(), WAIT));
    assert!(call(&mut api, &mut app, "asset.new.result", json!({}))["conflict"].is_null());
    call(&mut api, &mut app, "asset.new.keep", json!({}));

    // The same tag, and another tag whose source file is the same.
    assert!(check_target(&data, "mine", Made::Bitmap, r"ui\icons\badge").unwrap_err().contains("already"));
    assert!(check_target(&data, "mine", Made::Bitmap, r"decals\badge").unwrap_err().contains("exists"));
    assert!(check_target(&data, "mine", Made::Sound, r"sounds\badge").is_ok());

    let again = call(&mut api, &mut app, "asset.new", ask);
    assert!(app.imagegen.wait(again["id"].as_u64().unwrap(), WAIT));
    let r = call(&mut api, &mut app, "asset.new.result", json!({}));
    assert!(r["conflict"].as_str().unwrap().contains("already"), "{r}");
}

#[test]
fn a_new_tag_is_checked_without_writing_it() {
    use crate::app::assets::CreateAsset;

    let t = Temp::new("new-tag-check");
    let (_, mut app, _) = start(&t);
    let group = map::FourCC(*b"ligh");
    assert!(app.new_tag_check(None, group, "lights/lamp").is_ok());
    assert!(app.new_tag_check(Some("mine"), group, r"lights\lamp").is_ok());
    assert!(app.new_tag_check(Some("mine"), group, r"lights\").is_err());
    assert!(app.new_tag_check(Some("gone"), group, r"lights\lamp").is_err());

    let create = CreateAsset::Tag { group, path: r"lights\lamp".into(), maps: Default::default() };
    assert!(app.create_asset(create, "mine").is_ok());
    let why = keep_words(&app.new_tag_check(Some("mine"), group, r"lights\lamp").unwrap_err());
    assert!(why.contains("already"), "{why}");
}
