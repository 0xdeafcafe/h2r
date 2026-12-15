//! A converted damage effect's own screen flash
//! (docs/engine/sim-objects/damage-flash.md): a `before` and an `after`
//! around Halo 2's damage feedback `0x00153d10` (`points::DAMAGE_FLASH`).
//!
//! For a `jpt!` that carries an engine extension (a tag in another game's
//! format, `Jpt::extension_signature` or `h1_extension_signature`), the
//! `before` keeps the local user's tint as it stands, the feedback runs
//! whole (its rumble, camera impulse and shake are the tag's), and the
//! `after` puts the tint back and writes the response Halo 2 picked as the
//! tag wrote it (`engine::sim_objects::damage_flash`). A retail `jpt!` is
//! left to Halo 2's own flash. The engine names no game: the test is the
//! tag's extension word.

use std::sync::{Arc, Mutex};

use engine::sim_objects::damage_flash::{self, Response, Tint};
use guest_layout::Datum;
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::{Builder, Flow};
use sim_tags::generated::Jpt;

/// The hooks' label.
pub const LABEL: &str = "damage flash: a converted effect's own";

/// `tags::defs::EXTENSION_SIGNATURE`: the bytes `h2ex`.
const SIGNATURE: u32 = u32::from_le_bytes(*b"h2ex");

/// What the `before` kept for its `after`: one call at a time on the game
/// thread.
struct Pending {
    user: u32,
    scale: f32,
    responses: Vec<Response>,
    tint: Tint,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// A `jpt!`'s player responses as [`Response`]s.
pub fn responses(j: &Jpt) -> Vec<Response> {
    j.player_responses
        .iter()
        .map(|r| Response {
            response_type: r.response_type,
            kind: r.type_,
            priority: r.priority,
            duration: r.duration,
            fade: r.fade_function,
            intensity: r.maximum_intensity,
            colour: r.color,
        })
        .collect()
}

/// Whether `j` is in another game's format: it carries an extension.
pub fn converted(j: &Jpt) -> bool {
    j.extension_signature == SIGNATURE || j.h1_extension_signature == SIGNATURE
}

/// The `jpt!` `effect` when it is a converted one.
pub fn converted_effect(m: &dyn GuestMemory, effect: u32) -> Option<Arc<Jpt>> {
    crate::tag_store::record_in::<Jpt>(m, Datum(effect)).filter(|j| converted(j))
}

/// Put the tint back and write the response the hit picks.
fn own_flash(m: &mut dyn GuestMemory, p: &Pending) {
    if p.tint.write(m, p.user).is_err() {
        return;
    }
    let Ok(Some(shielded)) = damage_flash::shielded(m, p.user) else {
        return;
    };
    if let Some(r) = damage_flash::pick(&p.responses, shielded) {
        let _ = damage_flash::apply(m, p.user, r, p.scale);
    }
}

pub fn install(b: &mut Builder) {
    b.raw()
        .before(&points::DAMAGE_FLASH, LABEL, |c| {
            let user = c.arg_u32("user");
            let effect = c.arg_u32("effect");
            let scale = c.arg_u32("scale").map(f32::from_bits);
            let pending = (|| {
                let (user, effect, scale) = (user?, effect?, scale?);
                if user >= 4 {
                    return None;
                }
                let rt = Arc::clone(c.ctx.runtime());
                let mem = rt.memory();
                let j = converted_effect(&*mem, effect)?;
                let tint = Tint::read(&*mem, user).ok()?;
                Some(Pending { user, scale, responses: responses(&j), tint })
            })();
            *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = pending;
            Ok(Flow::Continue)
        })
        .optional();
    b.raw()
        .after(&points::DAMAGE_FLASH, LABEL, |c| {
            let Some(p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else {
                return Ok(());
            };
            let rt = Arc::clone(c.ctx.runtime());
            let mut mem = rt.memory();
            own_flash(&mut *mem, &p);
            Ok(())
        })
        .optional();
}
