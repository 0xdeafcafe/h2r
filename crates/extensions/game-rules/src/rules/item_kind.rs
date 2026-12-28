//! Which of a map's weapons and vehicles a script game has
//! (docs/extensions/forge/forge-map-variants-games-ai.md, "Game types").
//!
//! A placed item names up to four game types. The netgame equipment tick
//! (`0x15ae70`) and the starting equipment pass (`0x19ef40`) each ask the
//! engine object which game is running and hand the answer to the matcher
//! ([`points::ITEM_GAME_TYPE_MATCH`]) with the item's slots. Every script
//! game runs on one engine object, which answers Slayer
//! (`super::engine_object`), so [`register`] gives the matcher the kind of
//! the script instead: its `type` when that is a retail one, else the game
//! it `uses`, else Slayer ([`::rules::ir::Header::item_kind`]). The
//! object's own answer stays Slayer's for its other reader.
//!
//! The kind comes from the script the record names, which the record names
//! by its hash, so every machine that has the script answers alike. Only
//! the authority runs the equipment tick; a client is sent its items.

use std::sync::{Arc, Mutex};

use ::rules::types::Type;
use guest_layout::{GuestMemory, points};
use variants::ext::{Ext, Mode, Script};

use super::engine_object;
use super::feature::Shared;

/// The kind of the last script looked up by its record's prefix, so a game
/// whose script does not run (a Forge session's the start gate refused)
/// reads the script once and not at every item.
#[derive(Default)]
pub struct Named(Mutex<Option<([u8; 8], Type)>>);

impl Named {
    fn kind(&self, script: Script) -> Option<Type> {
        if script.mode != Mode::Rules {
            return None;
        }
        let mut last = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((prefix, kind)) = *last
            && prefix == script.prefix
        {
            return Some(kind);
        }
        let kind = super::header::script_item_kind(script)?;
        *last = Some((script.prefix, kind));
        Some(kind)
    }
}

/// The code the matcher compares an item's slots with, in a game on the
/// script index: the running script's kind, else that of the script the
/// record names, else Slayer's (Firefight, an editing session, a script
/// this machine lacks). `None` on any other index: the engine's own answer
/// stands.
pub fn code(m: &dyn GuestMemory, shared: &Shared, named: &Named) -> Option<i32> {
    kind(m, shared, named).map(Type::item_code)
}

pub(super) fn kind(m: &dyn GuestMemory, shared: &Shared, named: &Named) -> Option<Type> {
    let engine = m.u32(points::GAME_ENGINE.base).ok().filter(|&e| e != 0)?;
    if !engine_object::on_script_index(m, engine) {
        return None;
    }
    let running = shared.lock().running().map(super::runtime::Running::item_kind);
    let kind = running.or_else(|| {
        let block = super::guest::block(m).ok().flatten()?;
        named.kind(Ext::in_effect(&block).script)
    });
    Some(kind.unwrap_or(Type::Slayer))
}

/// The hook: the matcher's code, before it runs.
pub fn register(b: &mut hooks::Builder, shared: &Arc<Shared>) {
    let shared = Arc::clone(shared);
    b.raw().before(
        &points::ITEM_GAME_TYPE_MATCH,
        "rules: a map's items match the script's kind of game",
        move |c| {
            let rt = Arc::clone(c.ctx.runtime());
            let code = {
                let mem = rt.memory();
                code(&*mem, &shared, &shared.item_kind)
            };
            if let Some(code) = code {
                c.cpu.edx = code as u32;
            }
            Ok(hooks::Flow::Continue)
        },
    );
}
