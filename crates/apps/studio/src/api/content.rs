//! `content.*`: the disc folder's sources Home shows, and their installs
//! (`app::content_sources`; docs/apps/studio/agent-api/agent-api-workspace.md,
//! "The disc folder").

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::content_library::{self as library, Section};
use crate::app::content_sources::source_id;

/// How long `wait` holds the call for the first look at the folder.
const WAIT: Duration = Duration::from_secs(10);

pub struct ContentApi;

impl Provider for ContentApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::CONTENT_SOURCES,
                "The disc folder's sources as h2 ark finds them, by contents: each with its id, kind (halo2, mappack, dlc, halo2-vista, halo1-xbox, halo1-pc, ce, halo3), game, path, bytes, maps, state (new, stale, installed, installing, probe_failed, unsupported), whether ick opens its maps (`why_not` when not) and the install's job and progress while one runs; `unknown` lists the .iso and .map files no kind matched, with the reason. The folder is the one H2_DISC names or holds, else the checkout's disc/; `folder` looks in another from now on. The scan runs on a worker at start and again when the folder's fingerprint changes; `scanning` is true until the first look lands, and `wait` holds the call up to 10 s for it",
                r#"{"folder?":"string","wait?":"boolean"}"#,
                r#"{"folder":"string|null","scanning":"boolean","fingerprint?":"string","sources":"[{id,kind,label,game,path,bytes,maps,state,opens,why_not,job,progress}]","unknown":"[{path,reason}]","last_install?":"{source,ok,error}|null"}"#,
                r#"{"folder":"$CONTENT","wait":true}"#,
            ),
            def(
                m::CONTENT_LIST,
                "The Games page's content library: the cards of its My, Official and Downloaded sections (the My content row, the disc folder's rows with the converted Halo 1 maps, the Downloaded row). `section` (my, official or downloaded; every one when absent) picks whose cards `items` lists, `query` keeps the cards holding every word of it (in the title, kind, game, mode, source or detail), and `sections` counts the matches of each tab. My content is the edit target and the local content packages, map packages ick made and the open game type script's file, newest first; Official content is the disc folder's maps (the sources of content.sources) and the Halo 1 maps converted from them; Downloaded content is the map packages ick did not make (Live mod packs, imports) and the maps of a source opened from outside the disc folder. `wait` holds the call up to 10 s for the first look at the disc folder",
                r#"{"section?":"my|official|downloaded","query?":"string","wait?":"boolean"}"#,
                r#"{"sections":"[{section,label,count}]","items":"[{id,section,title,kind,game,mode,source,detail,description,picture,modified,opens,why_not}]"}"#,
                r#"{"section":"my","query":"lockout"}"#,
            ),
            def(
                m::CONTENT_INSTALL,
                "Install a source of the disc folder (`id` from content.sources, or a kind when the folder holds one of it) with the installer h2 ark runs, as the background job install-content; answered at once with the job's id (job.log has its lines, content.sources its progress). REFUSED while another install runs, for an unsupported source, for one installed and up to date, or for one the folder does not hold",
                r#"{"source":"string"}"#,
                r#"{"job":"integer","source":"string"}"#,
                r#"{"source":"ce"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !matches!(method, m::CONTENT_SOURCES | m::CONTENT_LIST | m::CONTENT_INSTALL) {
            return None;
        }
        Some(call(app, method, &P(params)))
    }
}

fn call(app: &mut App, method: &str, p: &P<'_>) -> Reply {
    match method {
        m::CONTENT_SOURCES => {
            if let Some(folder) = p.opt_str("folder")? {
                app.set_content_folder(PathBuf::from(folder));
            }
            if p.bool("wait")? {
                app.content_wait(WAIT);
            } else {
                app.poll_content();
            }
            Ok(app.content_json())
        }
        m::CONTENT_LIST => {
            let section = match p.opt_str("section")? {
                Some(s) => Some(Section::parse(s).ok_or_else(|| {
                    err(code::INVALID_PARAMS, format!("section: {s:?} is not my, official or downloaded"))
                })?),
                None => None,
            };
            let query = p.opt_str("query")?.unwrap_or_default();
            if p.bool("wait")? {
                app.content_wait(WAIT);
            } else {
                app.poll_content();
            }
            Ok(library::list_json(app, section, query))
        }
        m::CONTENT_INSTALL => {
            app.poll_content();
            let id = app
                .content_source(p.str("source")?)
                .map(|s| source_id(&s))
                .map_err(|e| err(code::REFUSED, e))?;
            let job = app.content_install(&id).map_err(|e| err(code::REFUSED, e))?;
            Ok(json!({"job": job, "source": id}))
        }
        _ => unreachable!(),
    }
}
