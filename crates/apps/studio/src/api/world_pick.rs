//! `world.pick` (docs/apps/studio/world-pick.md): what the World's hover
//! and click pick, anything the game drew (a cluster, an instance, water,
//! an object, a light, a lens flare, a decal, the sky), as the paired
//! game's `world.pick` records with the source Studio opens for each.
//!
//! The call to the game goes out at the next frame (`play::world_pick`),
//! one at a time: this asks and reads, never waits.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

const PICK: MethodDef = def(
    m::WORLD_PICK,
    "The World's pick of anything drawn (docs/apps/studio/world-pick.md): with `x` and `y` (fractions of the World's picture, 0 to 1) it asks the paired game's `world.pick` there at the next frame, as the pointer's hover does; with `select: true` as a click does, and the answer's seen record is selected: its cluster or instance definition as the selected area, its tag (shader, `ligh`, lens, bitmap, object definition) opened in the Inspector beside the World. Without params it reads: `pointer`, `pending`, `hover` (`at`, `hit`, `under`: the game's records with `id`, `key`, `kind`, `label`, `distance`, `point` and the source fields), `picked` (`record`, Studio's `label`, `area`, `tag`, `definition`, `under`) and `note`. REFUSED for a point with no game paired",
    r#"{"x?":"number","y?":"number","select?":"boolean"}"#,
    r#"{"asked":"boolean","pointer":"[x,y]|null","pending":"boolean","hover":"{at,hit,under}|null","picked":"{record,label,area,tag,definition,under}|null","note":"string|null"}"#,
    "{}",
);

pub struct WorldPickApi;

impl Provider for WorldPickApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![PICK]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::WORLD_PICK => Some(pick(app, &P(params))),
            _ => None,
        }
    }
}

fn pick(app: &mut App, p: &P) -> Reply {
    let (x, y) = (p.opt_f32("x")?, p.opt_f32("y")?);
    let select = p.get("select").and_then(Value::as_bool).unwrap_or(false);
    let at = match (x, y) {
        (None, None) if !select => None,
        (Some(x), Some(y)) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => Some([x, y]),
        (Some(_), Some(_)) => return Err(err(code::INVALID_PARAMS, "x and y are fractions of the picture, 0 to 1")),
        _ => return Err(err(code::INVALID_PARAMS, "x and y go together")),
    };
    if let Some(at) = at {
        if app.pairing.published.is_none() {
            return Err(err(code::REFUSED, "no game is paired (game.status says why)"));
        }
        let w = &mut app.pairing.world_pick;
        if select {
            w.click = Some(at);
        } else {
            w.point(Some(at));
        }
    }
    let mut v = app.pairing.world_pick.json();
    v["asked"] = json!(at.is_some());
    Ok(v)
}
