//! `lighting.at` (docs/apps/studio/level-lights.md, "What reaches a spot"):
//! which of the open level's lights reach one point of a surface, how much
//! each adds, what is in the way, and what the baked and the retail pages
//! hold there.
//!
//! The lights are the open level's rows and tags, unsaved edits and all. The
//! geometry is the saved map's as the light bake reads it
//! ([`cmd_live::lighting::probe`]), one BSP at a time on its own thread. The
//! sun is the sky tag's: this reads it and keeps none of its own.
use std::sync::mpsc;

use ::tags::effects::light::LightKind as Kind;
use cmd_live::lighting::probe::{Answer, Definition, Scene, Spot, State, TOUCH};
use level_packs::lightmap_bundle::{Bundle, Texel};
use scenario_edit::{BlockKind, MapSource};
use serde_json::{Value, json};

use super::lighting::{Bake, TagLook, f32_of, field, key_of, placed, short_name, tag_id_of, vec3_of};
use super::{App, TagDoc, extract::WORLD_UNIT_M};

/// The point asked about.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ask {
    pub point: [f32; 3],
    /// The way the surface faces; else the surface at the point says.
    pub normal: Option<[f32; 3]>,
    /// The way the point is seen from: a surface facing away is not the one.
    pub toward: Option<[f32; 3]>,
    pub bsp: Option<usize>,
}

/// The BSP held for the open map, and the read in flight.
#[derive(Default)]
pub struct LightProbe {
    /// The session world (`Session::world_rev`) it belongs to.
    world: Option<u64>,
    rx: Option<mpsc::Receiver<Result<Scene, String>>>,
    scene: Option<Scene>,
    /// Why the last read failed, told once.
    error: Option<String>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Each frame: takes a finished read, and lets go of a map that is no
    /// longer open.
    pub fn poll_light_probe(&mut self) {
        let world = self.session.is_open().then(|| self.session.world_rev());
        if self.light_probe.world.is_some() && self.light_probe.world != world {
            self.light_probe = LightProbe::default();
        }
        let Some(rx) = &self.light_probe.rx else { return };
        match rx.try_recv() {
            Ok(r) => self.finish_light_probe(r),
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.finish_light_probe(Err("the read of the level stopped".into())),
        }
    }

    fn finish_light_probe(&mut self, read: Result<Scene, String>) {
        self.light_probe.rx = None;
        match read {
            Ok(scene) => {
                self.light_probe.scene = Some(scene);
                self.light_probe.error = None;
            }
            Err(e) => self.light_probe.error = Some(e),
        }
    }

    fn start_light_probe(&mut self, ask: &Ask) -> Result<(), String> {
        let source = self.session.source().cloned().ok_or("no level is open")?;
        let palette = self.session.scene_palette.as_ref().map(|p| *p.words());
        let (point, bsp) = (ask.point, ask.bsp);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&source, point, bsp, palette.as_ref())))
                .unwrap_or_else(|_| Err("the read of the level's geometry panicked".into()));
            let _ = tx.send(read);
        });
        self.light_probe = LightProbe { world: Some(self.session.world_rev()), rx: Some(rx), scene: None, error: None };
        Ok(())
    }
}

fn read(source: &MapSource, point: [f32; 3], bsp: Option<usize>, palette: Option<&[u32; 256]>) -> Result<Scene, String> {
    let mut map = source.open().map_err(|e| format!("opening the map: {e}"))?;
    let mut files = ::assets::ResourceFiles::new();
    scenario_edit::scene::set_resource_files(&mut files, source).map_err(|e| format!("the map's resources: {e}"))?;
    Scene::read(&mut map, &mut files, point, bsp, palette).map_err(|e| format!("{e:#}"))
}

/// What lights the point `ask` names, or `{state: "reading"}` while the BSP
/// around it is read. `wait` holds the call until it is read, and reads the
/// level's lightmaps when nothing has drawn it yet.
pub fn at(app: &mut App, ask: &Ask, wait: bool) -> Result<Value, String> {
    if !app.session.is_open() {
        return Err("no level is open".into());
    }
    app.poll_light_probe();
    // A read for another point may be the one in flight: the second pass is
    // this one's own.
    for _ in 0..3 {
        let held = app.light_probe.scene.as_ref().is_some_and(|s| ask.bsp.map_or_else(|| s.holds(ask.point), |b| s.bsp == b));
        if held {
            return answer(app, ask, wait);
        }
        if let Some(e) = app.light_probe.error.take() {
            return Err(e);
        }
        if app.light_probe.rx.is_none() {
            app.start_light_probe(ask)?;
        }
        if !wait {
            return Ok(json!({"state": "reading"}));
        }
        let read = app.light_probe.rx.as_ref().map_or_else(|| Err("no read is in flight".into()), |rx| rx.recv().unwrap_or_else(|_| Err("the read of the level stopped".into())));
        app.finish_light_probe(read);
    }
    Err("the level's geometry did not settle on the point's BSP".into())
}

/// The light tag whose fields `read` gives, for the bake's shapes.
fn definition(read: &dyn Fn(&str) -> Value) -> Result<Definition, String> {
    let float = |path: &str| f32_of(&read(path)).ok_or_else(|| format!("its {path} does not read"));
    let kind = match read("kind").as_str() {
        Some("sphere") => Kind::Sphere,
        Some("orthogonal") => Kind::Orthogonal,
        Some("frustum") => Kind::Frustum,
        Some("pyramid") => Kind::Pyramid,
        _ => return Err("its kind does not read".into()),
    };
    let lightmap = match read("default_lightmap_setting").as_str() {
        Some("dynamic_only") => 0,
        Some("dynamic_with_lightmaps") => 1,
        Some("lightmaps_only") => 2,
        _ => return Err("its default_lightmap_setting does not read".into()),
    };
    Ok(Definition {
        kind,
        lightmap,
        radius: float("radius")?,
        near_width: float("near_width")?,
        height_stretch: float("height_stretch")?,
        field_of_view: float("field_of_view")?,
        falloff: float("falloff_distance")?,
        cutoff: float("cutoff_distance")?,
    })
}

/// A light's line: what it does, what it adds, and what is in its way.
fn line(doc: &TagDoc, id: String, name: String, tag: Option<String>, answer: &Answer, colour: [f32; 3]) -> (f32, Value) {
    let full = colour.map(|c| c.max(0.0) * answer.share);
    let lights = answer.state == State::Lights;
    let mut v = json!({
        "id": id,
        "name": name,
        "tag": tag,
        "state": answer.state.name(),
        "share": answer.share,
        "adds": if lights { full } else { [0.0; 3] },
        "distance": answer.distance,
        "metres": answer.distance.map(|d| d * WORLD_UNIT_M),
    });
    match &answer.state {
        State::Blocked(by) => {
            v["would_add"] = json!(full);
            v["blocked_by"] = json!({"at": by.at, "shader": by.shader.and_then(|s| key_of(doc, s))});
        }
        State::Unread(why) => v["why"] = json!(why),
        _ => {}
    }
    // Lights first, by what they add; then the blocked, by what they would.
    let order = match answer.state {
        State::Lights => 2e6,
        State::Blocked(_) => 1e6,
        _ => 0.0,
    };
    (order + (full[0] + full[1] + full[2]).min(1e5), v)
}

fn unread(why: impl Into<String>) -> Answer {
    Answer { state: State::Unread(why.into()), share: 0.0, distance: None }
}

fn answer(app: &mut App, ask: &Ask, wait: bool) -> Result<Value, String> {
    app.sync_tags();
    let scene = app.light_probe.scene.take().ok_or("the level's geometry is not read")?;
    let found = answer_in(app, &scene, ask, wait);
    app.light_probe.scene = Some(scene);
    found
}

fn answer_in(app: &App, scene: &Scene, ask: &Ask, wait: bool) -> Result<Value, String> {
    let spot = match ask.normal {
        Some(normal) => Spot { point: ask.point, normal },
        None => scene.surface_at(ask.point, ask.toward).ok_or_else(|| {
            format!("no surface of BSP {} within {:.2} m of the point: give a point on one, or a normal", scene.bsp, TOUCH * WORLD_UNIT_M)
        })?,
    };
    let doc = &app.tags;
    let mut lines = Vec::new();
    let mut elsewhere = 0;
    let (mut baked, mut live) = ([0.0f32; 3], [0.0f32; 3]);
    let block = app.session.scenario().ok_or("no level is open")?.block(BlockKind::LightFixtures);
    for (i, light) in placed(app).iter().enumerate() {
        let held = light.tag.filter(|id| key_of(doc, *id).is_some());
        // A tag a package adds is read from its source there.
        let coming = light.tag.filter(|_| held.is_none()).and_then(|id| app.lighting_tool.coming.get(&id));
        let read = |path: &str| match (held, coming) {
            (Some(id), _) => field(doc, id, path),
            (None, Some(c)) => c.field(path),
            (None, None) => Value::Null,
        };
        let key = held.and_then(|id| key_of(doc, id)).or_else(|| coming.map(|c| c.key.clone()));
        let name = key.as_deref().map_or_else(|| format!("Light {i}"), short_name);
        let look = held.map(|id| TagLook::read(doc, id)).or_else(|| coming.map(|c| c.look())).unwrap_or_default();
        let (mut mode, mut note) = (None, None);
        let answer = match (&key, block.entry(i)) {
            (None, _) => unread("its palette entry names no light tag of this map"),
            (_, None) => unread("its row does not read"),
            (Some(_), Some(row)) => {
                let gel = look.gel.as_deref().and_then(|g| tag_id_of(doc, g));
                match definition(&read).and_then(|d| scene.fixture(row, &d, gel).map_err(|e| format!("{e:#}"))) {
                    Err(why) => unread(why),
                    Ok(None) => {
                        elsewhere += 1;
                        continue;
                    }
                    Ok(Some(f)) => {
                        mode = Some(f.lightmap);
                        note = f.note;
                        match &f.light {
                            Ok(light) => scene.light_at(light, &spot),
                            Err(state) => Answer { state: state.clone(), share: 0.0, distance: None },
                        }
                    }
                }
            }
        };
        let colour = look.colour.unwrap_or_default();
        let (order, mut v) = line(doc, format!("placed:{i}"), name, key, &answer, colour);
        let bake = mode.map(|m| match m {
            0 => Bake::Dynamic,
            1 => Bake::Both,
            _ => Bake::Baked,
        });
        v["bake"] = json!(bake.map(Bake::name));
        // The bake takes the colour alone; the game's live light times both.
        v["intensity"] = json!(look.intensity);
        v["brightness"] = json!(read("brightness").as_array().and_then(|b| b.get(1)?.as_f64()));
        if let Some(note) = note {
            v["note"] = json!(note);
        }
        if answer.state == State::Lights {
            let into = if bake == Some(Bake::Dynamic) { &mut live } else { &mut baked };
            for k in 0..3 {
                into[k] += colour[k].max(0.0) * answer.share;
            }
        }
        lines.push((order, v));
    }
    lines.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut suns = Vec::new();
    for sun in &scene.suns {
        let key = format!("sky :{}", sun.name);
        let tag = tag_id_of(doc, &key);
        // The sky tag as it is open, else as the map was saved.
        let p = |name: &str| tag.map_or(Value::Null, |t| field(doc, t, &format!("lights[{}].parameters[0].{name}", sun.within)));
        let colour = match (vec3_of(&p("color")), f32_of(&p("power"))) {
            (Some(c), Some(power)) => c.map(|c| c * power),
            _ => sun.colour,
        };
        let answer = scene.sun_at(sun, &spot);
        let id = format!("sun:{}/{}", short_name(&key), sun.within);
        let name = if sun.within == 0 { "Sun".to_owned() } else { format!("Sky light {}", sun.within) };
        let (order, mut v) = line(doc, id, name, Some(key), &answer, colour);
        v["direction"] = json!(sun.direction);
        if answer.state == State::Lights {
            for k in 0..3 {
                baked[k] += colour[k].max(0.0) * answer.share;
            }
        }
        suns.push((order, v));
    }
    suns.sort_by(|a, b| b.0.total_cmp(&a.0));

    Ok(json!({
        "state": "ready",
        "bsp": scene.bsp,
        "point": spot.point,
        "normal": spot.normal,
        "lights": lines.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "suns": suns.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "elsewhere": elsewhere,
        "direct": {"baked": baked, "live_only": live},
        "page": page(app, scene.bsp, &spot, wait),
        "warnings": scene.warnings,
    }))
}

/// What the BSP's lightmap holds at the spot: the retail page's texel, and
/// our bake's when the BSP has one.
fn page(app: &App, bsp: usize, spot: &Spot, wait: bool) -> Value {
    let none = |why: String| json!({"retail": null, "ours": null, "why": why});
    if !wait && !app.session.native_loaded() {
        return none("the level's lightmaps are not read yet: open the World, or ask with wait".into());
    }
    let loads = app.session.native_world().map(|l| l.as_slice()).unwrap_or_default();
    let Some(load) = loads.iter().find(|l| l.bsp_index() == Some(bsp)) else {
        return none(format!("BSP {bsp}'s lightmaps did not read"));
    };
    let Some(at) = load.page_at(spot.point, spot.normal, TOUCH) else {
        return none(load.lightmap_error.clone().unwrap_or_else(|| "the surface has no lightmap page there".into()));
    };
    let bake = load.bake_note();
    json!({
        "page": at.key.page,
        "palette": at.key.palette,
        "uv": at.uv,
        "retail": {"size": at.size, "texel": at.texel, "stored": at.stored},
        "ours": load.bake().and_then(|b| ours(&b.bundle, u32::from(at.key.page), at.uv)),
        "bake": bake.map(|(source, why)| json!({"source": source, "why": why})),
    })
}

/// Our bake's texel under retail coordinates `uv` of `page`: its light on
/// the surface as it lies (linear, a retail page's 255 as 1), and that light
/// as the page stores it.
fn ours(bundle: &Bundle, page: u32, uv: [f32; 2]) -> Option<Value> {
    let p = bundle.pages.iter().find(|p| p.index == page)?;
    let size = [p.width, p.height];
    let uv = bundle.page_uv(page, uv)?;
    let texel: [u32; 2] = std::array::from_fn(|k| ((uv[k].clamp(0.0, 1.0) * size[k] as f32) as u32).min(size[k].saturating_sub(1)));
    let suns: Vec<[f32; 3]> = bundle.manifest.suns.iter().map(|s| s.colour).collect();
    let light = bundle.sample(Texel { page, mip: 0, x: texel[0], y: texel[1] })?.irradiance([0.0, 0.0, 1.0], &suns);
    Some(json!({
        "size": size,
        "texel": texel,
        "light": light,
        "stored": bundle.manifest.transfer.map(|t| t.encode(light)),
        "tier": bundle.manifest.tier,
    }))
}
