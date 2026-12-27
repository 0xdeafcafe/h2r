//! No building is stood in a level in the browser: the map is built again
//! out of the whole disc for it, and is one made in `h2studio`. The native
//! twin is `app/building/stand.rs`.

use building_chunks::Form;

use super::{SUFFIX, Standing};
use crate::app::App;
use crate::app::structure::StructureError::{self, Failed, Refused};
use crate::web::start::Ask;

const OFF: &str = "Not in the browser: a building stands in a map made in h2studio, which builds that map again out of your whole disc";

/// One building stood in a map: there is none.
pub(super) enum Stood {}

/// The build under way: there is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placing {}

/// A building that is being built into the map.
pub(crate) struct Placed {
    /// Why the ground does not meet it, when it does not.
    pub apart: Option<String>,
}

impl App {
    /// Why the building in hand cannot be stood in the level.
    pub(crate) fn building_place_off(&self) -> Option<String> {
        Some(OFF.into())
    }

    pub(crate) fn building_stand(&mut self) -> Result<Placed, StructureError> {
        Err(Refused(OFF.into()))
    }

    /// Gives the visitor the file of the building in hand. It names the
    /// structures and the steps, and holds nothing of the disc.
    pub(crate) fn building_download(&mut self) -> Result<(), StructureError> {
        let hand = self.building.in_hand()?;
        let text = hand.form().to_yaml().map_err(|e| Failed(e.to_string()))?;
        let name = format!("{}{SUFFIX}", self.building.name());
        self.start.ask(Ask::Download { name, bytes: text.into_bytes() });
        Ok(())
    }

    pub(super) fn building_stand_again(&mut self, stood: Box<Stood>, _undo: bool) -> Result<(), StructureError> {
        match *stood {}
    }

    pub(super) fn building_standing(&self, _name: &str, _form: &Form) -> Option<Standing> {
        None
    }

    pub(super) fn follow_standing(&mut self) {}

    /// Another level is shown.
    pub(in crate::app) fn building_left(&mut self) {
        let map = self.session.map_name().map(str::to_owned);
        self.building.left(map.as_deref());
    }
}
