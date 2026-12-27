//! A level of the disc, sculpted in Studio and written for the original
//! Xbox, put through the original's own loading code (`lifted::map_load`).

use std::io::{Read, Seek, SeekFrom};

use ::content::disc_mark;
use ::map::CacheTarget;
use anyhow::{Result, anyhow, bail};
use lifted::image::Image;
use lifted::map_load::{LEANS_ON, Loader, names_its_maps};

use super::held_disc::sculpt;
use super::note;
use super::tagdata_1::disc_map;
use crate::app::xbox::State;
use crate::app::{Action, App};

/// The header of the disc's map `name`.
fn header(app: &App, name: &str) -> Result<Vec<u8>> {
    let maps = app.session.disc_maps();
    let (_, source) = maps.iter().find(|(n, _)| n == name).ok_or_else(|| anyhow!("no {name}.map on the disc"))?;
    let (mut file, at, _) = source.reader_region()?;
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = vec![0; 0x800];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The file of the open level for the original.
fn made(app: &mut App) -> Result<Vec<u8>> {
    app.begin_xbox().map_err(|e| anyhow!(e))?;
    app.wait_xbox();
    match app.xbox_state() {
        State::Done(made) => made.bytes.clone().ok_or_else(|| anyhow!("it is stopped: {:?}", made.check.lines())),
        State::Failed(why) => bail!("{why}"),
        State::Working => bail!("it is still being made"),
    }
}

fn sculpted(name: &str) -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (_temp, mut app) = disc_map(&iso, name);
    let plain = made(&mut app)?;
    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    let strokes = sculpt(&mut app, 4.0, 0.6, 4)?;
    let file = made(&mut app)?;
    assert!(file != plain, "{name}: the strokes are not in the file");

    let survey = ::tags::cache_export::survey_map(&file, CacheTarget::Xbox)?;
    assert!(survey.is_clean() && survey.refused.is_empty(), "{name}: {survey:?}");
    assert!(!disc_mark::holds(&file), "{name}: our mark is in the file");
    let [menu, shared, campaign] = LEANS_ON.map(|other| header(&app, other));
    names_its_maps(&file, [&menu?, &shared?, &campaign?]).map_err(|e| anyhow!("{name}: {e}"))?;
    let mut loader = Loader::new(Image::require());
    for (what, bytes) in [("as it is", &plain), ("sculpted", &file)] {
        let took = loader.load(bytes).map_err(|e| anyhow!("{name}, {what}: {e}"))?;
        note(&format!("{name}, {what}: {} bytes, {strokes} strokes made after the first; {took:?}", bytes.len()));
    }
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and disc/default.xbe (or $H2_XBE)"]
fn the_originals_loader_takes_a_sculpted_multiplayer_level() -> Result<()> {
    sculpted("coagulation")
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and disc/default.xbe (or $H2_XBE)"]
fn the_originals_loader_takes_a_sculpted_campaign_level() -> Result<()> {
    sculpted("08b_deltacontrol")
}
