//! The renderer's calls as Studio makes them: to its state in this process,
//! or over the socket of a renderer in a process of its own.

use std::sync::Arc;

use ::level_view::state::Shared;
use ::level_view::wire::{
    self, AirParams, BodiesParams, DressParams, Eye, EyesParams, GroundParams, ImageParams, LevelLook, OpenParams,
    PlaceParams, PlantsParams, StandParams, Status, WaterParams,
};
use agent_proto::{CallError, Client, RpcError};
use level_packs::water_authored::Doc;
use serde_json::{Value, json};

use super::CALL;

/// One call's answer, or why it was refused or too slow, which the next may
/// do better at. The outer error is a renderer that is gone.
pub(super) type Answer<T> = Result<Result<T, String>, String>;

pub(super) trait Calls {
    fn open(&mut self, params: OpenParams) -> Answer<u64>;
    fn look(&mut self, look: LevelLook) -> Answer<()>;
    fn resize(&mut self, size: [u32; 2]) -> Answer<()>;
    fn place(&mut self, params: PlaceParams) -> Answer<()>;
    fn life(&mut self, params: PlaceParams) -> Answer<()>;
    fn bodies(&mut self, params: BodiesParams) -> Answer<()>;
    fn dress(&mut self, params: DressParams) -> Answer<()>;
    fn air(&mut self, params: AirParams) -> Answer<()>;
    fn water(&mut self, serial: u64, own: Doc) -> Answer<()>;
    fn ground(&mut self, params: GroundParams) -> Answer<()>;
    fn plants(&mut self, params: PlantsParams) -> Answer<()>;
    fn stand(&mut self, params: StandParams) -> Answer<()>;
    fn image(&mut self, params: ImageParams) -> Answer<()>;
    fn eyes(&mut self, eyes: Vec<Eye>) -> Answer<()>;
    /// The camera, as `render.view` has it.
    fn view(&mut self, pose: Value) -> Answer<()>;
    fn spare(&mut self) -> Answer<()>;
    fn status(&mut self) -> Answer<Status>;
}

/// The renderer in this process: each call is a function that takes the
/// value in and returns.
pub(super) struct Here(pub Arc<Shared>);

fn said<T>(method: &str, answer: Result<T, RpcError>) -> Result<T, String> {
    answer.map_err(|e| format!("{method}: {e}"))
}

impl Calls for Here {
    fn open(&mut self, params: OpenParams) -> Answer<u64> {
        Ok(said(wire::method::OPEN, self.0.open(params)))
    }

    fn look(&mut self, look: LevelLook) -> Answer<()> {
        Ok(said(wire::method::LOOK, self.0.look(look)))
    }

    /// A frame's size is the frame's own.
    fn resize(&mut self, _: [u32; 2]) -> Answer<()> {
        Ok(Ok(()))
    }

    fn place(&mut self, params: PlaceParams) -> Answer<()> {
        Ok(said(wire::method::PLACE, self.0.place(params).map(drop)))
    }

    fn life(&mut self, params: PlaceParams) -> Answer<()> {
        Ok(said(wire::method::LIFE, self.0.life(&params).map(drop)))
    }

    fn bodies(&mut self, params: BodiesParams) -> Answer<()> {
        Ok(said(wire::method::BODIES, self.0.bodies(params).map(drop)))
    }

    fn dress(&mut self, params: DressParams) -> Answer<()> {
        Ok(said(wire::method::DRESS, self.0.dress(&params)))
    }

    fn air(&mut self, params: AirParams) -> Answer<()> {
        Ok(said(wire::method::AIR, self.0.air(params)))
    }

    fn water(&mut self, serial: u64, own: Doc) -> Answer<()> {
        Ok(said(wire::method::WATER, self.0.water(WaterParams { serial, styles: own.styles, shores: own.shores })))
    }

    fn ground(&mut self, params: GroundParams) -> Answer<()> {
        Ok(said(wire::method::GROUND, self.0.ground(&params).map(drop)))
    }

    fn plants(&mut self, params: PlantsParams) -> Answer<()> {
        Ok(said(wire::method::PLANTS, self.0.plants(&params).map(drop)))
    }

    fn stand(&mut self, params: StandParams) -> Answer<()> {
        Ok(said(wire::method::STAND, self.0.stand(&params).map(drop)))
    }

    fn image(&mut self, params: ImageParams) -> Answer<()> {
        Ok(said(wire::method::IMAGE, self.0.image(&params)))
    }

    /// A frame's lenses are the frame's own.
    fn eyes(&mut self, _: Vec<Eye>) -> Answer<()> {
        Ok(Ok(()))
    }

    /// A frame's camera is the frame's own.
    fn view(&mut self, _: Value) -> Answer<()> {
        Ok(Ok(()))
    }

    fn spare(&mut self) -> Answer<()> {
        self.0.spare();
        Ok(Ok(()))
    }

    fn status(&mut self) -> Answer<Status> {
        Ok(Ok(self.0.status()))
    }
}

/// A renderer in a process of its own.
pub(super) struct Socket(pub Client);

impl Socket {
    fn call(&mut self, method: &str, params: Value) -> Answer<Value> {
        match self.0.call(method, params) {
            Ok(answer) => Ok(Ok(answer)),
            Err(e) if e.is_timeout() => Ok(Err(format!("{method}: no answer in {CALL:?}"))),
            Err(CallError::Rpc(e)) => Ok(Err(format!("{method}: {e}"))),
            Err(e) => Err(e.to_string()),
        }
    }

    fn tell(&mut self, method: &str, params: Value) -> Answer<()> {
        Ok(self.call(method, params)?.map(drop))
    }
}

impl Calls for Socket {
    fn open(&mut self, params: OpenParams) -> Answer<u64> {
        let answer = self.call(wire::method::OPEN, json!(params))?;
        let opened = answer.and_then(|v| serde_json::from_value::<wire::Opened>(v).map_err(|e| e.to_string()));
        Ok(opened.map(|opened| opened.serial))
    }

    fn look(&mut self, look: LevelLook) -> Answer<()> {
        self.tell(wire::method::LOOK, json!(look))
    }

    fn resize(&mut self, [width, height]: [u32; 2]) -> Answer<()> {
        self.tell(agent_proto::host_window::method::RESIZE, json!({"width": width, "height": height}))
    }

    fn place(&mut self, params: PlaceParams) -> Answer<()> {
        self.tell(wire::method::PLACE, json!(params))
    }

    fn life(&mut self, params: PlaceParams) -> Answer<()> {
        self.tell(wire::method::LIFE, json!(params))
    }

    fn bodies(&mut self, params: BodiesParams) -> Answer<()> {
        self.tell(wire::method::BODIES, json!(params))
    }

    fn dress(&mut self, params: DressParams) -> Answer<()> {
        self.tell(wire::method::DRESS, json!(params))
    }

    fn air(&mut self, params: AirParams) -> Answer<()> {
        self.tell(wire::method::AIR, json!(params))
    }

    fn water(&mut self, serial: u64, own: Doc) -> Answer<()> {
        self.tell(wire::method::WATER, json!(WaterParams { serial, styles: own.styles, shores: own.shores }))
    }

    fn ground(&mut self, params: GroundParams) -> Answer<()> {
        self.tell(wire::method::GROUND, json!(params))
    }

    fn plants(&mut self, params: PlantsParams) -> Answer<()> {
        self.tell(wire::method::PLANTS, json!(params))
    }

    fn stand(&mut self, params: StandParams) -> Answer<()> {
        self.tell(wire::method::STAND, json!(params))
    }

    fn image(&mut self, params: ImageParams) -> Answer<()> {
        self.tell(wire::method::IMAGE, json!(params))
    }

    fn eyes(&mut self, eyes: Vec<Eye>) -> Answer<()> {
        self.tell(wire::method::EYES, json!(EyesParams { eyes }))
    }

    fn view(&mut self, pose: Value) -> Answer<()> {
        self.tell(agent_proto_render::method::RENDER_VIEW, pose)
    }

    fn spare(&mut self) -> Answer<()> {
        self.tell(wire::method::SPARE, Value::Null)
    }

    fn status(&mut self) -> Answer<Status> {
        let answer = self.call(wire::method::STATUS, Value::Null)?;
        let read = |v| serde_json::from_value::<Status>(v).map_err(|e| format!("{}: {e}", wire::method::STATUS));
        // One that says what this cannot read is not this renderer.
        answer.map(read).map_or_else(|why| Ok(Err(why)), |status| status.map(Ok))
    }
}
