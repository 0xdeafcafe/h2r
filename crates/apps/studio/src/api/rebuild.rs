//! `game.rebuild`, `game.rebuild.status` and `game.rebuild.cancel`: build
//! the engine from this checkout and see it in the open level without
//! restarting Studio (`crate::app::rebuild`, `play::rebuild`,
//! docs/apps/studio/engine-loop.md).

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::rebuild::Part;

pub struct Rebuild;

const STATUS: &str = r#"{"id":"u64, counts this window's rebuilds","target":"game|renderer","state":"idle|building|cancelling|restarting|going_back|done|failed|cancelled","build":"{binary,profile,target,root,check,first}|null, target: cargo's target directory","progress":"{crate,step,done|null,total|null,elapsed_s}|null","errors":"[{file|null,line|null,col|null,message,crate,code|null}]","warnings":"u64","log":"[string], the build's last lines","result":"{state,stage:build|start|null,why|null,check,running:new|old|none,build_s,boot_s|null,first_picture_s|null,crates:[string],before|null,after|null,moment:{held,tick|null,why|null}|null}|null, the pictures as PNG paths; moment: whether the new game went on from where the old one was, else why its level started afresh"}"#;

impl Provider for Rebuild {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::GAME_REBUILD,
                "Build h2 with cargo from the checkout, profile and target directory the running game came from, then restart that game on the open level with its unsaved edits, camera, mode and live values, at the same moment where a machine snapshot can hold it. The game runs on until the build has worked. Answers at once: poll game.rebuild.status. check: true type-checks and restarts nothing. target: renderer builds and restarts only level-view, the process that draws the level without a game: the game is left alone",
                r#"{"target?":"game (default) | renderer","profile?":"string, a cargo profile (dev, release, play); the running h2's when absent","check?":"boolean"}"#,
                STATUS,
                "{}",
            ),
            def(
                m::GAME_REBUILD_STATUS,
                "The rebuild under way or the last one: its progress, the compile errors (also in the Error List), and what it gave: seconds to build, boot and first picture, the crates compiled, the World's picture before and after, and whether the game went on from the same moment",
                "{}",
                STATUS,
                "null",
            ),
            def(
                m::GAME_REBUILD_CANCEL,
                "Stop a rebuild's build; the game runs on as it was. Refused once the new game is starting (game.stop ends that)",
                "{}",
                r#"{"requested":"boolean"}"#,
                "null",
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::GAME_REBUILD => Some(start(app, &P(params))),
            m::GAME_REBUILD_STATUS => Some(Ok(app.rebuild.json())),
            m::GAME_REBUILD_CANCEL => Some(
                app.rebuild
                    .cancel()
                    .map(|()| json!({"requested": true}))
                    .map_err(|why| err(code::REFUSED, why)),
            ),
            _ => None,
        }
    }
}

fn start(app: &mut App, p: &P) -> Reply {
    let part = match p.opt_str("target")? {
        None => Part::Game,
        Some(name) => Part::parse(name)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("target: game or renderer, not {name}")))?,
    };
    let profile = p.opt_str("profile")?;
    let check = p.bool("check")?;
    app.start_rebuild(part, profile, check, false).map_err(|why| err(code::REFUSED, why))?;
    Ok(app.rebuild.json())
}
