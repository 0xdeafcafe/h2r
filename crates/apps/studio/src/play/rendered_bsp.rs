//! The paired game's side of the rendered BSP
//! (docs/apps/studio/bsp-editing.md, "The rendered BSP";
//! `app::rendered_bsp`): each frame the game's own active BSP (its
//! status's `at.bsp`) goes to the app, and a switch waiting there goes out
//! as `sim.bsp.switch {bsp, queue: true}`. The game stores it as the
//! script's `switch_bsp` does and answers at once, so the link is not held
//! through the load; the status says when the game has switched.

use serde_json::json;
use std::time::Instant;

use super::Play;
use super::link::Purpose;
use crate::App;
use crate::app::rendered_bsp::{Live, Switch};
use agent_proto::sim::method;

impl Play {
    pub(super) fn pump_rendered_bsp(&mut self, app: &mut App, now: Instant) {
        let on_level = self.is_paired()
            && self.map().is_some()
            && self.map() == app.session.map_name();
        let bsp = self.status.as_ref().and_then(|s| s.at.bsp).and_then(|b| u16::try_from(b).ok());
        let read_only = app.pairing.link.as_ref().is_some_and(|l| l.lab_read_only);
        let blocked = read_only || self.methods.is_some() && !self.has_method(method::BSP_SWITCH);
        let refusal = if !on_level {
            Some("no game runs this level".to_owned())
        } else if self.game_load().is_some() {
            Some("the game is loading the level".to_owned())
        } else if read_only {
            Some("the lab's game is read-only".to_owned())
        } else if self.methods.is_none() {
            Some("the game's methods are not in yet".to_owned())
        } else if !self.has_method(method::BSP_SWITCH) {
            Some("this game build has no sim.bsp.switch".to_owned())
        } else {
            None
        };
        let held = app.pairing.held && app.pairing.play_state == super::warm::PlayState::Idle;
        let live = Live { on_level, bsp, refusal, held, blocked };
        let frame = app.pairing.picture.as_ref().and_then(|p| Some((p.serial(), p.frame()?.rev)));
        let landed = live.held && app.areas.rendered.switch.is_some_and(|s| Some(s.to()) == live.bsp);
        app.rendered_bsp_tick(live, now);
        let r = &mut app.areas.rendered;
        if landed {
            r.awaiting_frame = frame;
            self.handover = Default::default();
        } else if frame != r.awaiting_frame {
            r.awaiting_frame = None;
        }
        if !held { return; }
        let Some(Switch::Queued { to, why }) = r.switch else {
            return;
        };
        if let Some(why_not) = r.live.refusal.clone() {
            app.rendered_bsp_refused(to, &why_not);
            return;
        }
        r.switch = Some(Switch::Loading { to, why, since: now });
        self.call(method::BSP_SWITCH, json!({"bsp": to, "queue": true}), Purpose::RenderBsp(to));
    }

    /// `sim.bsp.switch`'s answer: stored (the status shows the switch), or
    /// refused.
    pub(super) fn rendered_bsp_answer(&mut self, app: &mut App, to: u16, result: Result<serde_json::Value, agent_proto::RpcError>) {
        if let Err(e) = result {
            app.rendered_bsp_refused(to, &e.message);
        }
    }
}
