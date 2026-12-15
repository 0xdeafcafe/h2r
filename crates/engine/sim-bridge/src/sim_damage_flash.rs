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
//!
//! Every call, converted or not, is kept as the user's last feedback
//! (`damage_flash::remember`): the scale argument, the path Halo 2 takes
//! (`damage_flash::preset`) and whether the tint took it, for `hud.damage`.

use std::sync::{Arc, Mutex};

use engine::sim_objects::damage_flash::{self, Feedback, Path, Response, Tint};
use guest_layout::Datum;
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::{Builder, Flow};
use sim_tags::generated::Jpt;

/// The hooks' label.
pub const LABEL: &str = "damage flash: a converted effect's own, and every call kept";

/// `tags::defs::EXTENSION_SIGNATURE`: the bytes `h2ex`.
const SIGNATURE: u32 = u32::from_le_bytes(*b"h2ex");

/// What the `before` kept for its `after`: one call at a time on the game
/// thread.
struct Pending {
    user: u32,
    scale: f32,
    responses: Vec<Response>,
    tint: Tint,
    converted: bool,
    feedback: Feedback,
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

/// Put the tint back and write the response the hit picks; answers whether
/// it wrote.
fn own_flash(m: &mut dyn GuestMemory, p: &Pending) -> bool {
    if p.tint.write(m, p.user).is_err() {
        return false;
    }
    let Ok(Some(shielded)) = damage_flash::shielded(m, p.user) else {
        return false;
    };
    damage_flash::pick(&p.responses, shielded).is_some_and(|r| damage_flash::apply(m, p.user, r, p.scale).unwrap_or(false))
}

/// What the feedback will do with `responses` for local user `user`.
pub fn feedback(m: &dyn GuestMemory, user: u32, effect: u32, scale: f32, responses: &[Response], converted: bool) -> Option<Feedback> {
    let shielded = damage_flash::shielded(m, user).ok()??;
    let on_foot = damage_flash::on_foot(m, user).ok()?.unwrap_or(false);
    let response = damage_flash::pick_index(responses, shielded);
    let picked = response.map(|i| responses[i]);
    let (path, flash) = match picked {
        None => (Path::NoResponse, None),
        Some(r) if converted => (Path::Own, r.flashes().then_some(r)),
        Some(r) => damage_flash::preset(&r, shielded, on_foot),
    };
    Some(Feedback {
        tick: damage_flash::now(m).unwrap_or(0),
        effect,
        scale,
        scale_shape: damage_flash::scale_shape(m, scale),
        shielded,
        on_foot,
        response,
        response_duration: picked.map_or(0.0, |r| r.duration),
        path,
        flash,
        written: false,
    })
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
                let j = crate::tag_store::record_in::<Jpt>(&*mem, Datum(effect))?;
                let (responses, converted) = (responses(&j), converted(&j));
                let tint = Tint::read(&*mem, user).ok()?;
                let feedback = feedback(&*mem, user, effect, scale, &responses, converted)?;
                Some(Pending { user, scale, responses, tint, converted, feedback })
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
            let written = if p.converted {
                own_flash(&mut *mem, &p)
            } else {
                Tint::read(&*mem, p.user).is_ok_and(|t| t != p.tint)
            };
            damage_flash::remember(p.user, Feedback { written, ..p.feedback });
            Ok(())
        })
        .optional();
}
