//! `studio.update` and `studio.restart`: whether a newer Studio or game
//! is on disk, and the restart (`crate::update`,
//! docs/apps/studio/update.md).

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::Action;
use crate::play::pair::Request;

pub struct Update;

impl Provider for Update {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::STUDIO_UPDATE,
                "Whether ick's own executable on disk is newer than the running one, whether the h2 of the game ick started has been rebuilt, and the settings that wait on a restart; items are what the bar shows (restart names what its button restarts)",
                "{}",
                r#"{"studio":"{update_ready,watching,can_restart,restart_when_built,can_restart_when_built,restart_deferred}","game":"{out_of_date}","restart_needed":"[string]","items":"[{restart:studio|game,label,tip}]"}"#,
                "null",
            ),
            def(
                m::STUDIO_RESTART,
                "Restart the Studio window or its game. For Studio, held means the save question is open. Use what:status on the replacement window for the reopened records and timings. from_pid identifies the window that asked for restart",
                r#"{"what":"studio|game|status"}"#,
                r#"{"requested?":"boolean","held?":"boolean","from_pid?":"u32","state?":"idle|opening|opened|interrupted","pending?":"boolean","first_frame_ms?":"number","usable_frame_ms?":"number","parts?":"object"}"#,
                r#"{"what":"game"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::STUDIO_UPDATE => Some(Ok(app.update.json())),
            m::STUDIO_RESTART => Some(restart(app, &P(params))),
            _ => None,
        }
    }
}

fn restart(app: &mut App, p: &P) -> Reply {
    match p.str("what")? {
        "status" => Ok(app.restart_status()),
        "studio" => {
            if !app.update.can_relaunch() {
                return Err(err(
                    code::REFUSED,
                    "this editor has no window to restart: studio.restart needs the h2studio window",
                ));
            }
            app.dispatch(Action::RestartStudio);
            let held = app.pending().is_some();
            Ok(json!({"requested": true, "held": held, "from_pid": std::process::id()}))
        }
        "game" => {
            app.pairing.resolver.may_stop().map_err(|why| err(code::REFUSED, why))?;
            super::game_link::enqueue(app, Request::EndGame)?;
            super::game_link::enqueue(app, Request::StartOwn)
        }
        other => Err(err(
            code::INVALID_PARAMS,
            format!("Unknown restart target {other:?}. Use studio, game or status"),
        )),
    }
}
