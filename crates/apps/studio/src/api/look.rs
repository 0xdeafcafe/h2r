//! `look.measure`, `.suggest`, `.draft`, `.generate`, `.result`, `.accept`
//! and `.discard` (docs/apps/studio/concepts.md, "Flow 3" and "Proposed API
//! and review targets"; docs/apps/studio/agent-api/agent-api-media.md,
//! "Look"): the accepted key concept measured region by region, ranked
//! starter picks, a staged look and its exact patch. The socket measures,
//! stages and reads; it never confirms an outline or accepts. Accept is the
//! owner's, in the window (`app::look::LookAction`, the Review panel's
//! Accept on a `look_proposal` item): `look.accept` here is REFUSED.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::look::ManualSpec;

/// The `look.*` provider; drafts and proposals live on the app (`App::look`).
pub struct LookApi;

const SWATCHES: &str = "[{brush, role, polygon: [[x,y],...] (painting pixels)}]";

const METHODS: &[MethodDef] = &[
    def(
        m::LOOK_MEASURE,
        "Measure the package's accepted key concept (concepts/chosen.yaml's key; `set`, when given, must be it): every file is checked against the digest set.yaml pins and the passes are drawn again from the pinned camera (REFUSED, data.error look.stale, when the geometry changed; look.no_key when there is no accepted key). Each (brush, role) region the key view shows is qualified by the local check (supported outline matched within 2 px, eroded samples, clutter, occlusion) or skipped with its reason; an unregistered painting (another aspect) skips them all. Each role pools its qualified samples and ranks the role's curated starter picks by Oklab swatch distance; a pick with no swatch is listed, not ranked. `swatches` pairs a polygon drawn on the painting with a slot the view shows (the manual swatch for a shifted painting). `light` is the key's sun and fill (look-light/1): the qualified sides of one role facing the current sun and facing away give the sun's and the fill's colours and their ratio (direction and sun intensity kept), or `abstained` with why; `sky_tint` is the top quarter's background colour, a tint only. Nothing is written",
        r#"{"map?":"string (a package; default the open one)","set?":"string","swatches?":"[{brush, role, polygon: [[x,y],...] (painting pixels)}]"}"#,
        r#"{"map":"string","set":"string","key":"string","view":"{name,camera,renderer}","painting":"{path,sha256,size}","pinned":"{set_file,clay,id,legend,painting}","measured":"{registered,why,frame,regions:[{id,brush,role,pixels,unoccluded,faces,qualified,skip,local,colour,manual_swatch}],swatches:[{brush,role,polygon,manual,error,colour}],local_version}","roles":"[{role,from:[{brush,pixels,manual,view}],colour,ranked:[{material,distance}],missing_swatches}]","light":"{version,role,from,lit,shade,ratio,sun:{azimuth,elevation,color,intensity},fill:{color,intensity},kept,abstained,sky_tint}","swatches":"{from:given|disc,known,recipe}"}"#,
        "{}",
    ),
    def(
        m::LOOK_SUGGEST,
        "The deterministic draft of the accepted key: each role's nearest ranked pick from its pooled qualified samples, and the measured sun and fill (none when the light abstained), as look.draft takes it. A role no qualified region shows is left unassigned. Nothing is written",
        r#"{"map?":"string","set?":"string","swatches?":"[{brush, role, polygon}]"}"#,
        r#"{"map":"string","set":"string","key":"string","look":"{defaults:{role:material},swatches,sun?,fill?}","roles":"[...]","light":"object (as look.measure)","unassigned":"[role]","skipped":"[{brush,role,why}]","swatches":"object"}"#,
        "{}",
    ),
    def(
        m::LOOK_DRAFT,
        "Stage a look over the accepted key, checked row by row: `defaults` {role: material or {material, reason?, region?}} (a starter material that resolves; a pick outside the role's five nearest needs a reason and the qualified region, brush/role, it rests on) and `swatches`; `sun` {azimuth, elevation, color, intensity, reason?} and `fill` {color, intensity, reason?}, blockout.yaml's mood (a row the key did not measure needs a reason). REFUSED by row (data.error look.rows, data.rows) for an unknown role or material, a role no qualified region shows, an uncited pick, a bad swatch, a light value out of range (by field: sun.azimuth -360 to 360, sun.elevation over 0 up to 90, colours linear 0 to 1 and not black, sun.intensity over 0 up to 4, fill.intensity 0 to 4), and for fields this flow does not write: overrides (secondary views), mood (give sun and fill), lights, sky (a key of the base's skies, set by hand), fog (nothing a block-out builds keeps it), bitmaps, props, suggestions. The same look over the same key is the same draft. Nothing is written",
        r#"{"map?":"string","set?":"string","look":"{defaults:{role:material|{material,reason?,region?}},swatches?,sun?:{azimuth,elevation,color,intensity,reason?},fill?:{color,intensity,reason?}}"}"#,
        r#"{"draft":"integer","digest":"string","map":"string","set":"string","rows":"[{row,ok,why}]","look":"object"}"#,
        r#"{"look":{"defaults":{"floor":"starter/forerunner_floor"}}}"#,
    ),
    def(
        m::LOOK_GENERATE,
        "The proposal of a draft: the exact patch over blockout.yaml (level materials, and mood.sun and mood.fill, each a whole value), the conflicts kept out of it (authored or hand-edited values, a hand-set mood included, and default changes suppressed because they would repaint a face that follows a kept value), the impacted faces of each brush and role (visible in the key or hidden, ceilings inheriting walls included), the skipped regions, the regions whose outline the owner confirms, the files Accept writes with their digests now and after, the look.yaml text, the key's light, and before/after previews (each lit by its document's lights) and outline overlays in the cache. The candidate is build-checked. Leave it for the owner with review.add kind look_proposal, target {look_proposal: id}. The same draft over the same files is the same proposal. Nothing is written to the package",
        r#"{"draft":"integer"}"#,
        r#"{"id":"string","state":"ready|accepted|discarded","patch":"[{op,address,before,after}]","conflicts":"[{address,current,wanted,kind:authored|hand_edit|suppressed,why}]","impacts":"[{brush,role,before,after,faces,visible,hidden,via}]","light":"object","skipped":"[{brush,role,why}]","confirm":"[brush/role]","confirmed":"[string]","unconfirmed":"[string]","files":"[{path,before,after}]","look":"string","renders":"{before,after,painting,outlines}","review":"object","receipt":"object|null"}"#,
        r#"{"draft":1}"#,
    ),
    def(
        m::LOOK_RESULT,
        "A proposal as look.generate answered it, with its state, the owner's confirmations and, once accepted, Accept's receipt",
        r#"{"id":"string"}"#,
        r#"{"id":"string","state":"ready|accepted|discarded","...":"as look.generate"}"#,
        r#"{"id":"$LOOK"}"#,
    ),
    def(
        m::LOOK_ACCEPT,
        "REFUSED (data.error look.owner): the owner accepts a look in the Review panel, after confirming each measured outline. Accept writes look.yaml, look.receipt.json and the patched blockout.yaml (materials and mood) as one block-out undo step; review.wait reads the verdict",
        r#"{"id":"string"}"#,
        r#"{}"#,
        r#"{"id":"$LOOK"}"#,
    ),
    def(
        m::LOOK_DISCARD,
        "Drop a proposal: nothing is written. An accepted one is REFUSED (undo it in the block-out)",
        r#"{"id":"string"}"#,
        r#"{"id":"string","state":"discarded","written":"[]"}"#,
        r#"{"id":"$LOOK"}"#,
    ),
];

impl Provider for LookApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::LOOK_MEASURE => scope(&p).and_then(|(map, set, sw)| app.look_measure(map.as_deref(), set.as_deref(), &sw)),
            m::LOOK_SUGGEST => scope(&p).and_then(|(map, set, sw)| app.look_suggest(map.as_deref(), set.as_deref(), &sw)),
            m::LOOK_DRAFT => draft(app, &p),
            m::LOOK_GENERATE => p.u64("draft").and_then(|d| app.look_generate(d)),
            m::LOOK_RESULT => p.str("id").and_then(|id| app.look_result(id)),
            m::LOOK_ACCEPT => p.str("id").and_then(|id| {
                let mut e = err(
                    code::REFUSED,
                    format!("only the owner accepts look {id}: Accept the look_proposal item in the Review panel after confirming its outlines; review.wait reads the verdict"),
                );
                e.data = Some(json!({"error": "look.owner"}));
                Err(e)
            }),
            m::LOOK_DISCARD => p.str("id").map(str::to_owned).and_then(|id| {
                if app.look.proposal(&id).is_none() {
                    return Err(bad(format!("no look proposal {id:?} in this session")));
                }
                app.look_discard(&id).map_err(|e| err(code::REFUSED, e))
            }),
            _ => return None,
        })
    }
}

fn bad(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

fn draft(app: &mut App, p: &P) -> Reply {
    let map = p.opt_str("map")?.map(str::to_owned);
    let set = p.opt_str("set")?.map(str::to_owned);
    let look = p.get("look").cloned().ok_or_else(|| bad("look is required: {defaults, swatches?}"))?;
    app.look_draft(map.as_deref(), set.as_deref(), &look)
}

/// `map?`, `set?` and `swatches?`.
fn scope(p: &P) -> Result<(Option<String>, Option<String>, Vec<ManualSpec>), RpcError> {
    let map = p.opt_str("map")?.map(str::to_owned);
    let set = p.opt_str("set")?.map(str::to_owned);
    let swatches = match p.get("swatches") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|s| ManualSpec::parse(s).map_err(|e| bad(format!("swatches: {e}"))))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(bad(format!("swatches is {SWATCHES}"))),
    };
    Ok((map, set, swatches))
}
