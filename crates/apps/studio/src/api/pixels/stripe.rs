//! `pixels.stripe`: bands of one colour across what wears the picture in
//! front, on a layer that stays a stripe until something else paints on it
//! (`bitmap_edit::Stripe`, `app::bitmap_preview`). The Picture page's Stripe
//! tool lays the same ones. docs/apps/studio/agent-api/agent-api-workspace.md,
//! "Pixels".

use bitmap_edit::{Around, Stripe};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{bad, color_of, hex, no_doc, open, point, shape, subject_of};
use crate::App;
use crate::api::{MethodDef, P, Reply, RpcError, def, err};
use crate::app::bitmap_preview::{CM, Skin};

pub(super) const STRIPE: MethodDef = def(
    m::PIXELS_STRIPE,
    "Bands of one colour across what wears the picture, as wide on it wherever they go: they are cut and turned to fit every piece of the picture they meet. `op` put lays a new layer over the active one, set lays the stripe layer `layer` again with what is given and the rest as it was, read (the default) changes nothing. `along` is the way the bands follow one another: longest (the default), x, y, z or [x,y,z]. `bands` says where their middles are, 0 to 1 from one end of the thing to the other that way; `at` is a pixel of the picture to put one band on instead, and `facing` is then the way the surface looks there. `around` flat is only the faces that look the way `facing` does, round (the default) goes all the way round, through is that side and the far one. `wide` is in centimetres, `edge` how much of a band fades out (0 to 1), `wear` how much of the old wear of the lowest layer shows in it (0 to 1). `skips` names the parts it leaves alone, of `parts`, or `piece <n>`. `subject` picks what wears it, as in bitmap.preview. Another paint on the layer makes it plain pixels. One undo step, and the paired game takes it as it does a stroke",
    r#"{"op?":"read|put|set","tag?":"string","copy?":"integer","layer?":"integer","name?":"string","subject?":"auto|first|sphere|cube|plane|<user tag>","around?":"flat|round|through","along?":"longest|x|y|z|[x,y,z]","bands?":"[number (0 to 1)]","at?":"[x,y]","facing?":"[x,y,z]","wide?":"number (cm)","edge?":"number","color?":"[r,g,b,a]|string","wear?":"number","skips?":"[string]"}"#,
    r#"{"tag":"string","copy":"integer","copies":"integer","layer":"integer","layers":"[{index,name,visible}]","subject":"{kind:shape,shape}|{kind:user,tag}","long":"number (cm, along)","parts":"[string]","stripe":"{around,along,facing,bands,wide,edge,color,wear,skips}|null","faces":"integer","pieces":"integer","live":"boolean","history":"{undo,redo}"}"#,
    r##"{"op":"put","bands":[0.25,0.75],"wide":60,"around":"round","color":"#e8c15a","wear":0.5}"##,
);

fn around_id(a: Around) -> &'static str {
    match a {
        Around::Flat => "flat",
        Around::Round => "round",
        Around::Through => "through",
    }
}

fn way(v: &Value, what: &str) -> Result<[f32; 3], RpcError> {
    let a: Option<Vec<f64>> = v.as_array().filter(|a| a.len() == 3).and_then(|a| a.iter().map(Value::as_f64).collect());
    match a {
        Some(a) if a.iter().any(|v| *v != 0.0) => Ok([a[0] as f32, a[1] as f32, a[2] as f32]),
        _ => Err(bad(format!("{what}: [x, y, z], not all 0"))),
    }
}

fn along_of(v: &Value, skin: &Skin) -> Result<[f32; 3], RpcError> {
    let axis = |n: usize| std::array::from_fn(|k| if k == n { 1.0 } else { 0.0 });
    match v.as_str() {
        Some("longest") => Ok(axis(skin.longest())),
        Some("x") => Ok(axis(0)),
        Some("y") => Ok(axis(1)),
        Some("z") => Ok(axis(2)),
        Some(other) => Err(bad(format!("along {other:?}: longest, x, y, z or [x, y, z]"))),
        None => way(v, "along"),
    }
}

/// `was` with what `p` says of it.
fn said(p: &P, skin: &Skin, was: Stripe) -> Result<Stripe, RpcError> {
    let mut s = was;
    if let Some(v) = p.get("along") {
        let along = along_of(v, skin)?;
        let ([a, b], [c, d]) = (skin.reach(s.along), skin.reach(along));
        for band in &mut s.bands {
            *band = c + (*band - a) / (b - a).max(1e-6) * (d - c);
        }
        s.along = along;
    }
    if let Some(v) = p.get("bands") {
        let list: Option<Vec<f64>> = v.as_array().and_then(|a| a.iter().map(Value::as_f64).collect());
        let list = list.filter(|l| l.iter().all(|v| (0.0..=1.0).contains(v)));
        let [from, to] = skin.reach(s.along);
        let list = list.ok_or_else(|| bad("bands: a list of 0 to 1"))?;
        s.bands = list.into_iter().map(|v| from + (to - from) * v as f32).collect();
    }
    if let Some(v) = p.get("at") {
        let at = point(v, "at")?;
        let on = skin.map.hit_at(at).and_then(|hit| skin.place(&hit));
        let on = on.ok_or_else(|| bad("at: nothing that wears the picture shows that pixel"))?;
        s.bands = vec![s.place_of(on.at)];
        s.facing = on.facing;
    }
    if let Some(v) = p.get("facing") {
        s.facing = way(v, "facing")?;
    }
    if let Some(a) = p.opt_str("around")? {
        let all = [Around::Flat, Around::Round, Around::Through];
        s.around = all.into_iter().find(|k| around_id(*k) == a).ok_or_else(|| bad(format!("around {a:?}: flat, round or through")))?;
    }
    if let Some(cm) = p.opt_f32("wide")? {
        s.wide = cm / CM;
    }
    s.edge = p.opt_f32("edge")?.unwrap_or(s.edge);
    s.wear = p.opt_f32("wear")?.unwrap_or(s.wear);
    if let Some(v) = p.get("color") {
        s.colour = color_of(v)?;
    }
    if let Some(v) = p.get("skips") {
        let list: Option<Vec<&str>> = v.as_array().and_then(|a| a.iter().map(Value::as_str).collect());
        let list = list.ok_or_else(|| bad("skips: a list of names"))?;
        if let Some(name) = list.iter().find(|n| !skin.has_part(n)) {
            let known = if skin.parts().is_empty() { "its parts have no names".to_owned() } else { skin.parts().join(", ") };
            return Err(bad(format!("skips {name:?}: {known}, or \"piece <n>\" up to {}", skin.unwrap.pieces())));
        }
        s.skips = list.into_iter().map(str::to_owned).collect();
    }
    Ok(s)
}

fn told(s: &Stripe, skin: &Skin) -> Value {
    let [from, to] = skin.reach(s.along);
    let share = |b: &f32| (b - from) / (to - from).max(1e-6);
    json!({
        "around": around_id(s.around),
        "along": s.along,
        "facing": s.facing,
        "bands": s.bands.iter().map(share).collect::<Vec<_>>(),
        "wide": s.wide * CM,
        "edge": s.edge,
        "color": hex(s.colour),
        "wear": s.wear,
        "skips": s.skips,
    })
}

pub(super) fn stripe(app: &mut App, p: &P) -> Reply {
    open(app, p)?;
    let tag = app.pixels.tag.clone().unwrap_or_default();
    let count = app.pixels_doc().map_err(no_doc)?.layers().len();
    let at = p.opt_usize("layer")?.unwrap_or(app.pixels.active);
    if at >= count {
        return Err(bad(format!("layer {at}: the document has {count}")));
    }
    let op = p.opt_str("op")?.unwrap_or("read");
    if !["read", "put", "set"].contains(&op) {
        return Err(bad(format!("op {op:?}: read, put or set")));
    }
    let users = app.bitmap_users(&tag).unwrap_or_default();
    match p.opt_str("subject")?.map(|s| subject_of(&users, s)).transpose()? {
        Some(Some(subject)) => app.bitmap_preview.pick(&tag, subject),
        Some(None) => app.bitmap_preview.chosen = None,
        None => {}
    }
    let skin = app.bitmap_skin_now().map_err(|why| err(code::REFUSED, format!("what wears it takes no paint: {why}")))?;
    app.pixels.active = at;
    let now = app.stripe_picked();
    let over = app.pixels_doc().map_err(no_doc)?.layers().get(at).map(|n| n.id);
    let laid = match op {
        "put" => {
            if p.get("bands").is_none() && p.get("at").is_none() {
                return Err(bad("put: say where the bands go with `bands` or `at`"));
            }
            let along = std::array::from_fn(|k| if k == skin.longest() { 1.0 } else { 0.0 });
            let new = Stripe {
                around: Around::Round,
                along,
                facing: [0.0, 0.0, 1.0],
                bands: Vec::new(),
                wide: 4.0 / CM,
                edge: 0.0,
                colour: app.pixels.brush.color,
                wear: 0.0,
                skips: Vec::new(),
            };
            Some((None, said(p, &skin, new)?))
        }
        "set" => {
            let (id, was) = now.ok_or_else(|| bad(format!("layer {at} is no stripe: `op` put lays one")))?;
            Some((Some(id), said(p, &skin, was)?))
        }
        _ => None,
    };
    if let Some((id, stripe)) = laid {
        app.stripe_lay(None, id, over, &stripe, &skin).map_err(bad)?;
    }
    if let (true, Some(name)) = (op != "read", p.opt_str("name")?) {
        let id = app.stripe_picked().map(|(id, _)| id).ok_or_else(|| bad("the layer is no stripe"))?;
        app.picture_edit(None, |d| d.set(id, bitmap_edit::Change::Name(name.to_owned()))).map_err(bad)?;
    }
    let now = app.stripe_picked().map(|(_, s)| s);
    let is = now.as_ref().map(|s| skin.striped(s)).transpose().map_err(bad)?.unwrap_or_default();
    let along = now.as_ref().map_or_else(|| std::array::from_fn(|k| if k == skin.longest() { 1.0 } else { 0.0 }), |s| s.along);
    let [from, to] = skin.reach(along);
    let mut out = shape(app)?;
    out["subject"] = app.bitmap_preview_subject(&users).json();
    out["long"] = json!((to - from) * CM);
    out["parts"] = json!(skin.parts());
    out["stripe"] = now.as_ref().map_or(Value::Null, |s| told(s, &skin));
    out["faces"] = json!(is.faces.len());
    out["pieces"] = json!(is.pieces);
    Ok(out)
}
