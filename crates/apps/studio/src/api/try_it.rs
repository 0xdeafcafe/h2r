//! `preview.try`, `.do`, `.stop` and `.state`: a tag tried in Studio's own
//! game, as the tag page's Drive, Fire and Damage do (`play/try_it.rs`;
//! docs/apps/studio/design/tags.md, "Trying it in the game").
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::game_link::need_window;
use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::tag_api;
use crate::play::need::{self, Need};
use crate::play::try_it::{self, Kind, Op, Part};

/// The provider.
#[derive(Default)]
pub struct TryIt;

const STATE: &str = r#"{"on":"boolean","as":"drive|fire|damage|null","tag":"string|null","ready":"boolean (what was asked is done)","busy":"string|null (what it waits for)","stage":"boolean (the ramp, slope and drop stand)","thing":"string|null (the object in the game)","seats":"[string]","seat":"string|null","holds":"string|null (the weapon handed over)","keys":"boolean (the keyboard drives it)","why":"string|null (why the last one ended, or what could not be done)","starting":"string|null (why the game is being started, for a try that waits for it)"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::PREVIEW_TRY,
        "Try a tag in ick's own game on the open level: drive a vehicle, fire a weapon (or the first weapon of the level that fires a projectile or shows an effect), or shoot at a vehicle, a biped, a crate or a model to see its damage. A stage stands in clear air over the level, with a ramp, a slope and a drop, or boards at 5, 10, 20 and 30 units for fire; with no room it happens on the ground where the World looks. Edits to the tag reach it as they are made. With no game running it is started for it. Answers at once: read preview.state until ready. The game is driven with input.pad on its own socket. preview.stop puts the level, the player and the camera back",
        r#"{"tag":"string","as?":"drive|fire|damage (default: the first its kind has)","seat?":"string (drive: a seat's label, default the first)"}"#,
        STATE,
        r#"{"tag":"vehi:invented\\cart"}"#,
    ),
    def(
        m::PREVIEW_DO,
        "Do something to the tag preview.try is trying. start_over makes a new one at the start. For a vehicle being driven: upright turns it back on its wheels where it is, seat changes seat, and start, ramp, slope and drop put it there. For the others: hold hands over another weapon of the level. Refused until preview.state is ready",
        r#"{"do":"start_over|upright|seat|start|ramp|slope|drop|hold","seat?":"string (seat)","weapon?":"string (hold: a weap tag)"}"#,
        STATE,
        r#"{"do":"ramp"}"#,
    ),
    def(m::PREVIEW_STOP, "Stop trying a tag and put the level back as it was: what was made goes, the player stands where they stood, Edit or Play is as before and so is the World's camera. With nothing tried it does nothing", "{}", STATE, "null"),
    def(m::PREVIEW_STATE, "The tag being tried in the game, if one is, and why the last one ended", "{}", STATE, "null"),
];

impl Provider for TryIt {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::PREVIEW_TRY => start(app, &p),
            m::PREVIEW_DO => act(app, &p),
            m::PREVIEW_STOP => {
                // One that waits for the game is called off.
                if matches!(need::waiting(app), Some(Need::Drive | Need::Fire | Need::Damage)) {
                    app.pairing.play_due = None;
                    Ok(try_it::wire(app))
                } else if app.pairing.trying.on.is_some() {
                    ask(app, Op::Stop)
                } else {
                    Ok(try_it::wire(app))
                }
            }
            m::PREVIEW_STATE => Ok(try_it::wire(app)),
            _ => return None,
        })
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

/// Leaves it for the next frame. The answer is not ready: the frame has not
/// taken it.
fn ask(app: &mut App, op: Op) -> Reply {
    try_it::request(app, op).map_err(|why| err(code::REFUSED, why))?;
    let mut out = try_it::wire(app);
    out["ready"] = json!(false);
    Ok(out)
}

fn start(app: &mut App, p: &P) -> Reply {
    need_window(app)?;
    let tag = resolve(app, p)?;
    let group = app.tags.tag(tag).ok_or_else(|| err(code::REFUSED, "the open level does not have it"))?.group;
    let can = Kind::of(group);
    let kind = match p.opt_str("as")? {
        Some(id) => Kind::parse(id).ok_or_else(|| invalid("as: drive, fire or damage"))?,
        None => *can.first().ok_or_else(|| err(code::REFUSED, "a vehicle, a weapon, a projectile, an effect, a biped, a crate or a model is tried in the game"))?,
    };
    let seat = p.opt_str("seat")?.map(str::to_owned);
    if seat.is_some() && kind != Kind::Drive {
        return Err(invalid("seat: only a vehicle that is driven has one"));
    }
    ask(app, Op::Try { kind, tag, seat })
}

fn act(app: &mut App, p: &P) -> Reply {
    need_window(app)?;
    let op = match p.str("do")? {
        "start_over" => Op::Again,
        "upright" => Op::Upright,
        "seat" => Op::Seat(p.str("seat")?.to_owned()),
        "hold" => {
            let want = json!(p.str("weapon")?);
            Op::Hold(tag_api::lookup(&app.tags, &want).map_err(|e| invalid(format!("weapon: {e}")))?)
        }
        other => match Part::ALL.into_iter().find(|part| part.id() == other) {
            Some(part) => Op::Go(part),
            None => return Err(invalid("do: start_over, upright, seat, start, ramp, slope, drop or hold")),
        },
    };
    ask(app, op)
}
