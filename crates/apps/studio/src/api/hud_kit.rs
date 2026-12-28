//! The HUD bench's kit elements (docs/apps/studio/benches.md, "1. HUD",
//! slice H2), registered in [`super::seams`]: `hud.kit.list`, `read`, `set`,
//! `revert`, `new`, `copy`, `delete`, `move` and `render`. An element of ours is a source file of the package,
//! `content/<package>/huds/<hud>.hud.yaml`, so every write here is a file of
//! the checkout, never a patch of a map.
//!
//! An element names a template, the retail widget whose art, anchor and
//! registration it copies ([`hud_kit::model::Art::Widget`]). `hud.kit.new`
//! takes one and copies its placement, so a new picture starts as Halo 2's
//! own and never blank; words and the game's own bar copy none ([`PLAIN`]).
//! `differs` lists each field that departs from the
//! template, and a departure with no `why:` fails `check.run`'s `hud.kit`
//! ([`departures_without_why`]).
//!
//! The template is read from the kit's synthetic map
//! ([`hud_kit::Source::synthetic`]): its widgets are invented, with the
//! placement of retail's, so the files do not need the disc.

use std::path::{Path, PathBuf};

use content::package::{Kind as ItemKind, Manifest};
use hud_edit::Mode;
use hud_edit::shapes::WINDOWS;
use hud_kit::model::{Element, Hud};
use hud_kit::{Describe, Source, data, layout::Profile, pieces, preview, views};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, RpcError, def, err};
use crate::App;
use crate::app::hud_kit::{Departure, Drawing, File, PLAIN, Why, anchor_name, departed, departures, files, find, piece_of, shoot, shoot_all, state_names};
use crate::app::package_hud::NewPiece;
use crate::app::pieces::Front;
use crate::app::shapes::{modes_of, of_shots};

/// The provider.
#[derive(Default)]
pub struct HudKit;

const METHODS: &[MethodDef] = &[
    def(
        m::HUD_KIT_LIST,
        "The kit HUDs of the checkout's packages (`content/<package>/huds/*.hud.yaml`): name, package, file, how many elements, and the reading error of a file the kit refuses. Needs a checkout (REFUSED without one)",
        "{}",
        r#"{"huds":"[{name,package,path,elements,error?}]"}"#,
        "{}",
    ),
    def(
        m::HUD_KIT_READ,
        "One kit HUD (or the built-in fullscreen preview superbounce-all, with no file): each element's id, kind, place (`at`: anchor, full, half, quarter, registration), art, `why`, and `differs`, the fields that depart from the retail widget its art copies (anchor, registration), each with the kit's and the template's value. `states` are the named states `hud.kit.render` draws",
        r#"{"hud":"string"}"#,
        r#"{"hud":"string","package":"string|null","path":"string|null","states":"[string]","elements":"[{id,kind,at,art,why?,differs:[{field,kit,template}]}]"}"#,
        r#"{"hud":"kit-example"}"#,
    ),
    def(
        m::HUD_KIT_SET,
        "Set one field of an element of the HUD's file: `field` is a dotted path (`at.full`, `at.anchor`, `at.registration`, `longest`, `art.name`, `why`), `value` any JSON (null removes the field). The result is read as a kit HUD before the file is written, so a value the kit refuses is REFUSED and the file stays. Its lines are written out again; every other line of the file and every comment stays",
        r#"{"hud":"string","element":"string","field":"string","value":"any"}"#,
        r#"{"path":"string","element":"string","field":"string","differs":"[{field,kit,template}]"}"#,
        r#"{"hud":"kit-example","element":"kit.example.meter","field":"at.full","value":[12,40]}"#,
    ),
    def(
        m::HUD_KIT_NEW,
        "Add an element. An `icon` (default) or a `meter` is made from a template: the retail widget `template` (`<hud>:<widget>`, the hud a tag name, empty for the player's) whose art, anchor, offsets and registration the element copies. The other kinds copy none and take no template; `bar` is a meter with the game's own bar. `at` is its number in the order they are drawn, last when left out. With `package` and no file of that name, makes the HUD's file and lists it as a `hud` item in the package's manifest. There is no blank picture: a missing or unknown template is REFUSED, and so is a taken id. The game draws an element once the package's code gives its id a value",
        r#"{"hud":"string","id":"string","template?":"string","kind?":"icon|meter|text|message|prompt|banner|training|navpoint|bar","at?":"integer","package?":"string"}"#,
        r#"{"path":"string","element":"string","created":"boolean","differs":"[{field,kit,template}]"}"#,
        r#"{"hud":"kit-example","id":"kit.example.copy","template":"ui\\hud\\scoreboard:bomb_defusal","kind":"meter"}"#,
    ),
    def(
        m::HUD_KIT_COPY,
        "Copy elements of a HUD's file, in the same HUD or into `to`, each with its lines and the comment over it. They go before the element number `at` in the order they are drawn: after the last of them when left out, or after every other in another HUD. A copy whose id is taken is numbered (`sb.arm-2`); `elements` are the new ids. A step of doc.undo",
        r#"{"hud":"string","elements":"[string]","to?":"string","at?":"integer"}"#,
        r#"{"path":"string","elements":"[string]"}"#,
        r#"{"hud":"kit-example","elements":["kit.example.meter"]}"#,
    ),
    def(
        m::HUD_KIT_DELETE,
        "Take elements out of a HUD's file, each with its lines and the comment over it. `elements` are the ids left, in the order they are drawn. A step of doc.undo",
        r#"{"hud":"string","elements":"[string]"}"#,
        r#"{"path":"string","elements":"[string]"}"#,
        r#"{"hud":"kit-example","elements":["kit.example.meter"]}"#,
    ),
    def(
        m::HUD_KIT_MOVE,
        "Put elements before the element number `at` in the order they are drawn, in the order they have (`at` as many as there are: last). The game draws every picture before every text, so the order counts among the pictures and among the texts. `elements` are all the ids in their new order. A step of doc.undo",
        r#"{"hud":"string","elements":"[string]","at":"integer"}"#,
        r#"{"path":"string","elements":"[string]"}"#,
        r#"{"hud":"kit-example","elements":["kit.example.meter"],"at":0}"#,
    ),
    def(
        m::HUD_KIT_REVERT,
        "Put an element back as it was when Studio first opened its HUD, `why` with it, and write the file. doc.undo takes this and every hud.kit.set back while the HUD is in front. The reply is hud.kit.read's",
        r#"{"hud":"string","element":"string"}"#,
        r#"{"hud":"string","package":"string|null","path":"string|null","states":"[string]","elements":"[{id,kind,at,art,why?,differs:[{field,kit,template}]}]"}"#,
        r#"{"hud":"kit-example","element":"kit.example.meter"}"#,
    ),
    def(
        m::HUD_KIT_RENDER,
        "Draw a checkout HUD or the built-in fullscreen superbounce-all preview to a PNG outside Git. Layout defaults to halo2. State defaults to the first from hud.kit.read. An unregistered HUD has one state, shown. Each offset is the translated anchor offset in the requested mode, null if unavailable. `shapes` draws every mode at 4:3, 16:9 and 21:9 side by side, out at the window's edges or `centred`, and `cells` says where each is; the elements are still those of `mode`.",
        r#"{"hud":"string","layout?":"halo1|halo2|halo3","state?":"string","mode?":"full|half|quarter","shapes?":"boolean","centred?":"boolean","out?":"string"}"#,
        r#"{"path":"string","width":"integer","height":"integer","layout":"string","sensor":"[x,y]","split_sensor":"[x,y]","pogo_offset":"[x,y]","score_offset":"[x,y]","state":"string","mode":"string","elements":"[{id,anchor,offset,rect,shown,drawn,text}]","cells?":"[{window,mode,at:[x,y],size:[w,h],frame:[left,top,right,bottom]}]"}"#,
        r#"{"hud":"kit-example","out":"$OUT/kit.png"}"#,
    ),
];

impl Provider for HudKit {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::HUD_KIT_LIST => Some(list(app)),
            m::HUD_KIT_READ => Some(read(app, &p)),
            m::HUD_KIT_SET => Some(set(app, &p)),
            m::HUD_KIT_REVERT => Some(revert(app, &p)),
            m::HUD_KIT_NEW => Some(new(app, &p)),
            m::HUD_KIT_COPY => Some(copy(app, &p)),
            m::HUD_KIT_DELETE => Some(delete(app, &p)),
            m::HUD_KIT_MOVE => Some(move_to(app, &p)),
            m::HUD_KIT_RENDER => Some(render(app, &p)),
            _ => None,
        }
    }
}

fn checkout(app: &App) -> Result<PathBuf, RpcError> {
    Ok(crate::app::hud_kit::checkout(app)?)
}

impl From<Why> for RpcError {
    fn from(why: Why) -> Self {
        match why {
            Why::Params(words) => err(code::INVALID_PARAMS, words),
            Why::Refused(words) => err(code::REFUSED, words),
            Why::Failed(words) => err(code::FAILED, words),
        }
    }
}

/// Read the same layouts as the draft preview in one checkout scan.
/// As in `find`, the first file declaring a name wins.
pub(super) fn check_layouts(app: &App, target: Option<&str>) -> (std::collections::HashMap<&'static str, Hud>, Vec<(String, String)>) {
    let mut layouts = std::collections::HashMap::new();
    let mut invalid = Vec::new();
    if let Some(root) = app.ui_screens.edit.ours.package_checkout() {
        for f in files(&root) {
            match data::parse(&f.text) {
                Ok(hud) => {
                    layouts.entry(hud.name).or_insert(hud);
                }
                Err(e) => {
                    let stem = f.path.file_name().and_then(|n| n.to_str())
                        .and_then(|n| n.strip_suffix(".hud.yaml")).unwrap_or_default();
                    if target.is_none_or(|t| t == stem) {
                        invalid.push((stem.to_owned(), format!("{}: {e}", f.path.display())));
                    }
                }
            }
        }
    }
    (layouts, invalid)
}

fn parse(f: &File) -> Result<Hud, RpcError> {
    data::parse(&f.text).map_err(|e| err(code::REFUSED, format!("{}: {e}", f.path.display())))
}

fn failed(e: impl std::fmt::Display) -> RpcError {
    err(code::FAILED, format!("{e}"))
}

pub(crate) fn list(app: &App) -> Reply {
    let checkout = checkout(app)?;
    let huds: Vec<Value> = files(&checkout)
        .iter()
        .map(|f| match data::parse(&f.text) {
            Ok(h) => json!({
                "name": h.name,
                "package": f.package,
                "path": f.path.display().to_string(),
                "elements": h.elements.len(),
            }),
            Err(e) => json!({
                "name": Value::Null,
                "package": f.package,
                "path": f.path.display().to_string(),
                "elements": 0,
                "error": e.to_string(),
            }),
        })
        .collect();
    Ok(json!({ "huds": huds }))
}

/// Whether the checkout has a kit HUD named `name`.
pub fn in_checkout(app: &App, name: &str) -> bool {
    app.ui_screens
        .edit
        .ours
        .package_checkout()
        .is_some_and(|c| files(&c).iter().any(|f| data::parse(&f.text).is_ok_and(|h| h.name == name)))
}

/// The departures of the kit HUDs of the checkout that give no `why:` for
/// them, as `check.run`'s `hud.kit` reports them. The HUDs the build
/// carries (`data::BUILTIN`) are checked against the disc's art by `h2 hud
/// sheet`, not here.
pub fn departures_without_why(app: &App, target: Option<&str>) -> Vec<(String, String)> {
    let Some(checkout) = app.ui_screens.edit.ours.package_checkout() else {
        return Vec::new();
    };
    let Ok(mut src) = Source::synthetic() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in files(&checkout) {
        let Ok(hud) = data::parse(&f.text) else {
            continue;
        };
        if data::BUILTIN.iter().any(|(n, _)| *n == hud.name) || target.is_some_and(|t| t != hud.name) {
            continue;
        }
        let whys = data::whys(&f.text);
        for d in departures(&mut src, &hud) {
            if !whys.iter().any(|(id, _)| *id == d.element) {
                out.push((
                    hud.name.to_owned(),
                    format!(
                        "{} departs from its template at {} ({} not {}) and gives no `why:`",
                        d.element, d.field, d.kit, d.template
                    ),
                ));
            }
        }
    }
    out
}

fn departure_json(d: &Departure) -> Value {
    json!({"field": d.field, "kit": d.kit, "template": d.template})
}

fn place_json(e: &Element) -> Value {
    json!({
        "anchor": anchor_name(e.at.anchor),
        "full": [e.at.full.0, e.at.full.1],
        "half": e.at.half.map(|h| json!([h.0, h.1])),
        "quarter": e.at.quarter.map(|q| json!([q.0, q.1])),
        "registration": e.at.registration,
    })
}

/// The combined view is a built-in preview, never an editable package file.
fn preview_hud(app: &App, name: &str) -> Result<(Hud, Option<File>), RpcError> {
    if name == views::superbounce_all::NAME {
        return Ok((views::superbounce_all::All.hud(), None));
    }
    let file = find(&checkout(app)?, name)?;
    Ok((parse(&file)?, Some(file)))
}

fn read(app: &mut App, p: &P) -> Reply {
    let (hud, file) = preview_hud(app, p.str("hud")?)?;
    let mut src = Source::synthetic().map_err(failed)?;
    let departures = departures(&mut src, &hud);
    let whys = file.as_ref().map(|f| data::whys(&f.text)).unwrap_or_default();
    let elements: Vec<Value> = hud
        .elements
        .iter()
        .map(|e| {
            let mut v = json!({
                "id": e.id,
                "kind": e.kind.name(),
                "at": place_json(e),
                "art": e.kind.art().map(|a| format!("{a:?}")),
                "differs": departures.iter().filter(|d| d.element == e.id).map(departure_json).collect::<Vec<_>>(),
            });
            if let Some((_, why)) = whys.iter().find(|(id, _)| id == e.id) {
                v["why"] = json!(why);
            }
            v
        })
        .collect();
    Ok(json!({
        "hud": hud.name,
        "package": file.as_ref().map(|f| &f.package),
        "path": file.as_ref().map(|f| f.path.display().to_string()),
        "states": state_names(&hud),
        "elements": elements,
    }))
}

fn set(app: &mut App, p: &P) -> Reply {
    let name = p.str("hud")?;
    let f = find(&checkout(app)?, name)?;
    let element = p.str("element")?;
    let field = p.str("field")?;
    let value = p.get("value").ok_or_else(|| err(code::INVALID_PARAMS, "value is required"))?;
    // The screen's own route, so it is a step of its Undo.
    app.package_put(name, element, &[(field.to_owned(), value.clone())], None).map_err(|e| err(code::REFUSED, e))?;
    let hud = preview_hud(app, name)?.0;
    let mut src = Source::synthetic().map_err(failed)?;
    let differs: Vec<Value> = departures(&mut src, &hud)
        .iter()
        .filter(|d| d.element == element)
        .map(departure_json)
        .collect();
    Ok(json!({
        "path": f.path.display().to_string(),
        "element": element,
        "field": field,
        "differs": differs,
    }))
}

fn revert(app: &mut App, p: &P) -> Reply {
    let name = p.str("hud")?;
    let element = p.str("element")?;
    find(&checkout(app)?, name)?;
    app.package_put_back(name, element).map_err(|e| err(code::REFUSED, e))?;
    read(app, p)
}

/// The template `<hud>:<widget>`.
fn template_of(text: &str) -> Result<(&str, &str), RpcError> {
    match text.rsplit_once(':') {
        Some((hud, widget)) if !widget.is_empty() => Ok((hud, widget)),
        _ => Err(err(
            code::REFUSED,
            "template: <hud>:<widget>, the retail widget the element copies (an empty hud is the player's); there is no blank element",
        )),
    }
}

fn new(app: &mut App, p: &P) -> Reply {
    let checkout = checkout(app)?;
    let hud_name = p.str("hud")?;
    let id = p.str("id")?;
    let template = p.opt_str("template")?;
    let kind = p.opt_str("kind")?.unwrap_or("icon");
    let what = match (kind, PLAIN.iter().find(|(name, _)| *name == kind)) {
        ("icon" | "meter", _) => {
            let (hud, widget) = template_of(template.unwrap_or_default())?;
            NewPiece::Like { hud: hud.to_owned(), widget: widget.to_owned(), meter: kind == "meter" }
        }
        (_, Some((name, _))) if template.is_none() => NewPiece::Plain(*name),
        (_, Some(_)) => return Err(err(code::INVALID_PARAMS, format!("template: {kind:?} copies none; leave it out"))),
        _ => {
            let plain = PLAIN.map(|(name, _)| name).join(", ");
            return Err(err(code::INVALID_PARAMS, format!("kind: icon, meter, {plain}, not {kind:?}")));
        }
    };
    let piece = piece_of(&what, id)?;
    let at = p.opt_usize("at")?;

    let existing = files(&checkout).into_iter().find_map(|f| data::parse(&f.text).ok().filter(|h| h.name == hud_name).map(|h| (f.path, h)));
    let created = existing.is_none();
    let path = match existing {
        Some((path, hud)) => {
            if hud.element(id).is_some() {
                return Err(err(code::REFUSED, format!("{id:?} is an element already")));
            }
            app.package_insert(hud_name, at, &[piece]).map_err(|e| err(code::REFUSED, e))?;
            path
        }
        None => {
            let package = p.opt_str("package")?.ok_or_else(|| {
                err(code::INVALID_PARAMS, format!("package: no kit HUD {hud_name:?} yet; the package its file goes in"))
            })?;
            if !hud_name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
                return Err(err(code::INVALID_PARAMS, format!("hud {hud_name:?}: letters, digits, '-', '_' and '.'")));
            }
            let path = checkout.join("content").join(package).join("huds").join(format!("{hud_name}.hud.yaml"));
            let none = format!("name: {}\nelements: []\n", pieces::quoted(hud_name));
            let (text, _) = pieces::put(&none, 0, &[piece]).map_err(|e| err(code::REFUSED, e))?;
            list_item(&checkout, &path)?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| failed(format!("{}: {e}", dir.display())))?;
            }
            std::fs::write(&path, &text).map_err(|e| failed(format!("{}: {e}", path.display())))?;
            path
        }
    };
    let hud = preview_hud(app, hud_name)?.0;
    let differs: Vec<Value> = departed(&hud)
        .iter()
        .filter(|d| d.element == id)
        .map(departure_json)
        .collect();
    Ok(json!({
        "path": path.display().to_string(),
        "element": id,
        "created": created,
        "differs": differs,
    }))
}

/// The elements a call names: a list with something in it.
fn ids(p: &P) -> Result<Vec<String>, RpcError> {
    let list = p.get("elements").and_then(Value::as_array).filter(|l| !l.is_empty());
    let ids: Option<Vec<String>> = list.and_then(|l| l.iter().map(|id| id.as_str().map(str::to_owned)).collect());
    ids.ok_or_else(|| err(code::INVALID_PARAMS, "elements: a list of the ids of elements"))
}

fn copy(app: &mut App, p: &P) -> Reply {
    let from = p.str("hud")?;
    let to = p.opt_str("to")?.unwrap_or(from);
    let ids = ids(p)?;
    let file = find(&checkout(app)?, to)?;
    let refused = |e: String| err(code::REFUSED, e);
    let copies = app.package_take(from, &ids).map_err(refused)?;
    let at = p.opt_usize("at")?.or_else(|| (to == from).then(|| app.package_after(from, &ids)).flatten());
    let made = app.package_insert(to, at, &copies).map_err(refused)?;
    Ok(json!({"path": file.path.display().to_string(), "elements": made}))
}

/// The file of `name` and the ids it has.
fn listed(app: &App, name: &str) -> Reply {
    let file = find(&checkout(app)?, name)?;
    let ids: Vec<&str> = parse(&file)?.elements.iter().map(|e| e.id).collect();
    Ok(json!({"path": file.path.display().to_string(), "elements": ids}))
}

fn delete(app: &mut App, p: &P) -> Reply {
    let name = p.str("hud")?;
    let ids = ids(p)?;
    find(&checkout(app)?, name)?;
    app.package_delete(name, &ids).map_err(|e| err(code::REFUSED, e))?;
    listed(app, name)
}

fn move_to(app: &mut App, p: &P) -> Reply {
    let name = p.str("hud")?;
    let (ids, at) = (ids(p)?, p.usize("at")?);
    find(&checkout(app)?, name)?;
    app.package_move(name, &ids, at).map_err(|e| err(code::REFUSED, e))?;
    listed(app, name)
}

/// Lists the HUD file `path` as a `hud` item of its package's manifest.
fn list_item(checkout: &Path, path: &Path) -> Result<(), RpcError> {
    let package_dir = path
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| failed(format!("{}: no package folder", path.display())))?;
    let manifest_path = package_dir.join("package.toml");
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| err(code::REFUSED, format!("{}: {e} (a package has a package.toml)", manifest_path.display())))?;
    let mut manifest = Manifest::from_toml(&text).map_err(|e| err(code::REFUSED, e.to_string()))?;
    let rel = path
        .strip_prefix(package_dir)
        .map_err(|_| failed(format!("{} is not under {}", path.display(), checkout.display())))?;
    let rel = hostfs::slash_path(rel);
    if manifest.items.iter().any(|i| i.kind == ItemKind::Hud && i.source.as_deref() == Some(rel.as_str())) {
        return Ok(());
    }
    manifest.items.push(content::package::Item {
        kind: ItemKind::Hud,
        source: Some(rel),
        inputs: Vec::new(),
        tag: None,
        maps: Default::default(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    });
    manifest.validate().map_err(|e| err(code::REFUSED, e.to_string()))?;
    let now = manifest.to_toml_over(&text).map_err(|e| err(code::REFUSED, e.to_string()))?;
    std::fs::write(&manifest_path, now).map_err(|e| failed(format!("{}: {e}", manifest_path.display())))
}

fn render(app: &mut App, p: &P) -> Reply {
    let layout = p.opt_str("layout")?.unwrap_or("halo2");
    let profile = Profile::named(layout)
        .ok_or_else(|| err(code::INVALID_PARAMS, "layout: halo1, halo2 or halo3"))?;
    let (hud, _) = preview_hud(app, p.str("hud")?)?;
    let mode = match p.opt_str("mode")? {
        Some(s) => preview::parse_mode(s).ok_or_else(|| err(code::INVALID_PARAMS, "mode: full, half or quarter"))?,
        None => Mode::Full,
    };
    if hud.name == views::superbounce_all::NAME && mode != Mode::Full {
        return Err(err(code::INVALID_PARAMS, "superbounce-all is fullscreen only"));
    }
    let sheet = if p.bool("shapes")? {
        let modes = modes_of(&Front::Package(hud.name.to_owned()));
        let all = shoot_all(app, &hud, profile, modes, p.opt_str("state")?)?;
        Some(of_shots(&WINDOWS, all.iter().map(|d| &d.shot), !p.bool("centred")?))
    } else {
        None
    };
    let Drawing { shot, hud, state } = shoot(app, &hud, profile, mode, p.opt_str("state")?)?;
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir().join("hud").join(format!("{}-kit.png", hud.name)),
    };
    super::docs::outside_git(&out)?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| failed(format!("{}: {e}", dir.display())))?;
    }
    let canvas = sheet.as_ref().map_or(&shot.canvas, |s| &s.canvas);
    canvas.write_png(&out).map_err(|e| failed(format!("{}: {e:#}", out.display())))?;
    let elements: Vec<Value> = shot
        .elements
        .iter()
        .map(|d| {
            let element = hud.element(d.id).expect("shot of this HUD");
            json!({
                "id": d.id, "anchor": anchor_name(element.at.anchor), "offset": element.at.offset(mode),
                "rect": d.rect.as_ref().map(|r| r.pixels()), "shown": d.shown, "drawn": d.drawn, "text": d.text,
            })
        })
        .collect();
    let mut said = json!({
        "path": out.display().to_string(),
        "width": canvas.width,
        "height": canvas.height,
        "layout": layout,
        "sensor": profile.sensor,
        "split_sensor": profile.split_sensor,
        "pogo_offset": profile.pogo_offset,
        "score_offset": profile.score_offset,
        "state": state,
        "mode": preview::mode_name(mode),
        "elements": elements,
    });
    if let Some(sheet) = &sheet {
        said["cells"] = super::hud::cells(sheet, None);
    }
    Ok(said)
}
