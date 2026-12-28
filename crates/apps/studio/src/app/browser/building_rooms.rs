//! Building from single pieces in the browser: a page keeps no level's
//! pieces between two visits, and cutting one takes a page minutes, so the
//! tool says it needs ick on the computer. The computer's twin is
//! `app/building/rooms/read.rs`.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use building_kit::Style;
use level_read::rooms::Pieces;

use super::super::job::Say;
use super::{Came, InRooms};
use crate::app::App;

const WHY: &str = "Building from single pieces needs ick on your computer: the browser cannot keep a level's pieces";
pub(super) const OFF: Option<&str> = Some(WHY);

pub(super) struct Disc;
type Worker = (Receiver<Came>, Say);

impl App {
    pub(super) fn rooms_source(&self) -> Option<Disc> {
        None
    }
}

pub(super) fn pieces(_: Disc, _: Style) -> Result<Worker, String> {
    Err(WHY.into())
}

pub(super) fn paint(_: Disc, _: Arc<Pieces>) -> Result<Worker, String> {
    Err(WHY.into())
}

pub(super) fn fill(_: Arc<InRooms>) -> Result<Worker, String> {
    Err(WHY.into())
}

pub(super) fn more(_: Arc<InRooms>, _: u64) -> Result<Worker, String> {
    Err(WHY.into())
}
