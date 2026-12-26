//! `h2studio extract` (`h2 studio extract`): the Extract tool with no
//! window and no socket (docs/apps/studio/extract.md, "From the command
//! line"). The words are `studio_proto::extract`'s; the work is the agent
//! API's own `tag.browse`, `extract.plan` and `extract.run`, called in this
//! process, so the files are the ones the page writes.
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use studio_proto::extract::{Ask, HELP, parse, print};
use studio_proto::method as m;

use crate::api::Api;
use crate::app::{Action, App};

/// Runs the command over `args`, everything after `extract`. A tag that
/// fails is named, and the exit status is 1.
pub fn run(args: &[String]) -> Result<()> {
    let Some(ask) = parse(args)? else { HELP.exit() };
    let mut app = App::new();
    if let Some(data) = &ask.data {
        app.set_data_root(data.clone());
    }
    let printed = print(&ask, &answer(&mut app, &ask)?);
    print!("{}", printed.out);
    eprint!("{}", printed.err);
    if printed.failed {
        std::process::exit(1);
    }
    Ok(())
}

/// Opens the source, shows the map's tags as the disc has them (no
/// package's changes) and answers `extract.plan` or `extract.run`.
pub(crate) fn answer(app: &mut App, ask: &Ask) -> Result<Value> {
    let source = editor_core::default_disc(ask.source.clone())
        .ok_or_else(|| anyhow!("no Halo 2 disc: give --disc or --folder, or set $H2_DISC"))?;
    app.audition.headless = true;
    app.perform(Action::OpenSource(source), false).map_err(|e| anyhow!("{e}"))?;
    let mut api = Api::new();
    let mut call = |method: &str, params: Value| api.call(app, method, params).map_err(|e| anyhow!("{}", e.message));
    call(m::TAG_BROWSE, json!({ "map": ask.map }))?;
    call(if ask.plan { m::EXTRACT_PLAN } else { m::EXTRACT_RUN }, ask.params.clone())
}
