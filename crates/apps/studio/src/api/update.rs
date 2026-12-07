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
                "Whether Studio's own executable on disk is newer than the running one, whether the h2 of the game Studio started has been rebuilt, and the settings that wait on a restart; items are what the bar shows (restart names what its button restarts)",
                "{}",
                r#"{"studio":"{update_ready,watching,can_restart}","game":"{out_of_date}","restart_needed":"[string]","items":"[{restart:studio|game,label,tip}]"}"#,
                "null",
            ),
            def(
                m::STUDIO_RESTART,
                "Restart Studio (it closes and starts again with the same arguments, reopening the level and chain; unsaved edits hold it behind the save prompt, held answers true) or the game Studio started (stop, then start on the open document). Studio needs the window; the game needs the game link and a game Studio started",
                r#"{"what":"studio|game"}"#,
                r#"{"requested":"boolean","held?":"boolean, the unsaved-changes prompt is waiting"}"#,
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
        "studio" => {
            if !app.update.can_relaunch() {
                return Err(err(
                    code::REFUSED,
                    "this editor has no window to restart: studio.restart needs the h2-editor window",
                ));
            }
            app.dispatch(Action::RestartStudio);
            let held = app.pending().is_some();
            Ok(json!({"requested": true, "held": held}))
        }
        "game" => {
            app.pairing.resolver.may_stop().map_err(|why| err(code::REFUSED, why))?;
            super::game_link::enqueue(app, Request::EndGame)?;
            super::game_link::enqueue(app, Request::StartOwn)
        }
        other => Err(err(
            code::INVALID_PARAMS,
            format!("what is studio or game, not {other:?}"),
        )),
    }
}
