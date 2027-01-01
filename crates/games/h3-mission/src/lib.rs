//! A Halo 3 campaign mission, translated whole for Halo 2
//! (docs/games/h3/missions.md): every script by rule, every squad, zone,
//! point and flag, written into the scenario `h3-convert` made of its
//! structures and objects.
//!
//! | Part | What it does |
//! |---|---|
//! | [`cast`] | squad groups, squads and their starts |
//! | [`ground`] | script points, firing positions, cameras, titles, seats |
//! | [`orders`] | AI objectives, and an order for each task |
//! | [`tasks`] | the scripts that hand the tasks to squads |
//! | [`zones`] | zone sets as Halo 2's structures |
//! | [`vignettes`] | the scenes a script plays with the mission's actors |
//! | [`films`] | the films: their cameras, actors, sounds and effects |
//! | [`screens`] | the camera whose picture is on the screens |
//! | [`lines`] | what is said, by whom, and for how long |
//! | [`names`] | the value a script holds for a thing of the level |
//! | [`calls`] | what becomes of a builtin Halo 2 lacks |
//! | [`script`] | the scripts, as source |
//! | [`compile`] | the source, as tables in the scenario |
//!
//! No script of the mission's is in the repository: these are the rules,
//! and the import reads the player's own disc.

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h1_store::{Built, Refs};
use h3_convert::scenario::Converted;
use h3_map::campaign::Mission;
use h3_map::campaign::scripts::{Kind, Program};
use h3_map::{H3Map, campaign};
use map::build::Block;
use tags::repo::TagKey;

pub mod blocks;
pub mod calls;
pub mod cast;
pub mod compile;
pub mod counts;
pub mod films;
pub mod ground;
pub mod halo2;
pub mod lines;
pub mod losses;
pub mod names;
pub mod orders;
pub mod screens;
pub mod script;
pub mod tasks;
#[cfg(test)]
mod tests;
pub mod text;
pub mod vignettes;
pub mod zones;

use cast::Cast;
use counts::Counts;
use films::Films;
use ground::{Points, Seats, Slot};
use halo2::Halo2;
use lines::Lines;
use losses::Losses;
use names::Names;
use orders::Objectives;
use script::Translator;
use zones::Zones;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Halo3(#[from] h3_map::Error),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn invalid(why: impl Into<String>) -> Error {
    Error::Invalid(why.into())
}

/// The missions this translates. The two films of the campaign have
/// nothing to play and keep their own writer.
pub fn translates(stem: &str) -> bool {
    !campaign::cutscene_level(stem)
}

/// What became of a mission.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub counts: Counts,
    pub groups: usize,
    pub squads: usize,
    pub starts: usize,
    pub zones: usize,
    pub firing_positions: usize,
    pub points: usize,
    /// Syntax slots the scripts take of the 65,535 there are.
    pub nodes: usize,
    /// The takes the scripts say, and how many seconds they are together.
    pub lines: usize,
    pub speech: f32,
    /// The dialogue tag that holds them, to be stored: the scenario names it.
    pub dialogue: Option<Built>,
    /// What was left out, a line each.
    pub losses: Vec<String>,
}

impl Report {
    /// The numbers, in one line for a person.
    pub fn summary(&self) -> String {
        format!(
            "{}; {} squads in {} groups with {} starts; {} zones with {} firing positions; {} script points; {} script nodes; {} lines of {:.0} seconds",
            self.counts.summary(),
            self.squads,
            self.groups,
            self.starts,
            self.zones,
            self.firing_positions,
            self.points,
            self.nodes,
            self.lines,
            self.speech,
        )
    }
}

/// Translates the mission into `scenario`, over whatever squads, zones and
/// scripts it has. `written` are the tags the import wrote, the only ones a
/// script or a squad can name, `lines` the mission's dialogue and `films` its
/// films. A failure leaves `scenario` as it was.
#[allow(clippy::too_many_arguments)]
pub fn write<R: Read + Seek>(
    scenario: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    slots: &[Slot],
    written: &BTreeSet<TagKey>,
    halo2: &Halo2,
    lines: Lines,
    films: Films,
) -> Result<Report> {
    let (mut root, mut refs) = (scenario.root.clone(), scenario.refs.clone());
    let (report, _) = translate(&mut root, &mut refs, map, mission, slots, written, halo2, lines, films)?;
    scenario.root = root;
    scenario.refs = refs;
    Ok(report)
}

/// The translation itself, and the scripts as they were compiled.
#[allow(clippy::too_many_arguments)]
fn translate<R: Read + Seek>(
    root: &mut Block,
    refs: &mut Refs,
    map: &H3Map<R>,
    mission: &Mission,
    slots: &[Slot],
    written: &BTreeSet<TagKey>,
    halo2: &Halo2,
    lines: Lines,
    films: Films,
) -> Result<(Report, hs::Scenario)> {
    let prefix = h1_store::key::Game::Halo3.prefix();
    let source = &mission.scenario.root;
    let program = Program::read(source)?;
    let mut losses = Losses::default();

    let mut names = Names::read(map, source, root);
    names.cameras = ground::write_cameras(root, source);
    names.titles = ground::write_titles(root, refs, map, source, written, prefix);
    names.points = Points::read(source, root, &mut losses);
    names.cast = Cast::read(map, source, written, prefix, &mut losses);
    names.objectives = Objectives::read(map, source, program.scripts.len(), &mut losses);
    names.seats = Seats::read(map, source, seats_named(&program), written, prefix);
    names.written = written.clone();
    names.prefix = prefix.to_owned();
    names.lines = lines;
    names.films = films;
    if !films::can_play(halo2) {
        losses.add("films: none plays: Halo 2's scripts do not name all that a film is made of");
    }
    films::stage(root, refs, &program, &mut names, &mut losses);

    let mut left_out = LeftOut::Nothing;
    let (counts, zones, compiled) = loop {
        let mut translator = Translator::new(&program, halo2, &names, Zones::read(mission, slots, root));
        left_out.apply(&mut translator);
        let definitions = translator.translate();
        let Translator { counts, zones, .. } = translator;

        let scripts = definitions.iter().filter(|d| d.kind.is_some());
        let commands = scripts.enumerate().filter(|(_, d)| d.kind == Some("command_script"));
        names.command_scripts = commands.map(|(i, d)| (d.name.clone(), i as u32)).collect();
        let mut refused = Losses::default();
        match compile::compile(&definitions, &names, halo2, &mut refused) {
            Ok(compiled) => {
                losses.append(refused);
                break (counts, zones, compiled);
            }
            Err(why) => left_out = left_out.more(why, &mut losses)?,
        }
    };
    counts.lose(&mut losses);
    compile::check(&compiled, halo2, &mut losses)?;
    compile::install(root, refs, &compiled, &names);

    let command = |name: &str| names.command_scripts.get(name).and_then(|&i| u16::try_from(i).ok());
    names.cast.write(root, refs, command)?;
    names.points.write(root, slots);
    names.seats.write(root, refs);
    let dialogue = names.lines.write(root, refs)?;
    let (lines, speech) = names.lines.said();
    names.write_flags(root);
    zones.write(root);
    let zoned = ground::write_zones(root, source, slots, &names.objectives.zones(), &mut losses);
    names.objectives.write(root, &names.cast, &zoned.rows);

    let report = Report {
        counts,
        groups: names.cast.groups.len(),
        squads: names.cast.squads.len(),
        starts: names.cast.squads.iter().map(|s| s.starts.len()).sum(),
        zones: zoned.rows.iter().map(Vec::len).sum(),
        firing_positions: zoned.positions,
        points: names.points.sets.iter().map(|s| s.points.len()).sum(),
        nodes: compiled.nodes().len(),
        lines,
        speech,
        dialogue,
        losses: losses.lines(),
    };
    Ok((report, compiled))
}

/// The animation graphs the mission's scripts play, its films aside: no
/// object of the level names some of them.
pub fn graphs(mission: &Mission) -> Result<BTreeSet<String>> {
    tags_named(mission, "animation_graph")
}

/// The effects the mission's scripts set off, outside its films.
pub fn effects(mission: &Mission) -> Result<BTreeSet<String>> {
    tags_named(mission, "effect")
}

fn tags_named(mission: &Mission, ty: &str) -> Result<BTreeSet<String>> {
    let program = Program::read(&mission.scenario.root)?;
    let played = program.scripts.iter().filter(|s| !calls::is_film(&s.root)).flat_map(|s| s.root.walk());
    let named = played.filter(|e| e.ty == ty && matches!(e.kind, Kind::Literal(_)));
    let named = named.filter_map(|e| e.name.as_deref()).filter(|name| !name.is_empty() && *name != "none");
    Ok(named.map(|name| names::tag_path(name).to_owned()).collect())
}

/// The editor folders the mission's scripts make or remove whole.
pub fn folders(mission: &Mission) -> Result<BTreeSet<usize>> {
    let program = Program::read(&mission.scenario.root)?;
    let named = program.scripts.iter().flat_map(|s| s.root.walk()).filter(|e| e.ty == "folder");
    let all = blocks::rows(&mission.scenario.root, "editor_folders");
    let index = |e: &campaign::scripts::Expr| match (e.name.as_deref(), &e.kind) {
        (Some(name), _) => all.iter().position(|r| blocks::text(r, "name").eq_ignore_ascii_case(name)),
        (None, Kind::Literal(word)) => Some((word >> 16) as usize),
        _ => None,
    };
    Ok(named.filter_map(index).collect())
}

/// Every seat text the scripts name, with the run Halo 3 compiled it to.
fn seats_named(program: &Program) -> Vec<(String, u32)> {
    let all = program.scripts.iter().chain(&program.globals).flat_map(|d| d.root.walk());
    all.filter(|e| e.ty == "unit_seat_mapping")
        .filter_map(|e| match e.kind {
            Kind::Literal(run) => Some((e.name.clone()?, run)),
            _ => None,
        })
        .collect()
}

/// What is left out of scripts that do not fit, the least missed first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum LeftOut {
    Nothing,
    /// The developers' own scripts, which only a console runs.
    Spare,
    Vignettes,
    Films,
}

impl LeftOut {
    fn apply(self, translator: &mut Translator<'_>) {
        if self >= Self::Spare {
            translator.spare = spare(translator.program, &translator.names.objectives);
        }
        translator.vignettes.on &= self < Self::Vignettes;
        translator.films &= self < Self::Films;
    }

    /// The next to go, `why` the scripts do not compile with it. The mission
    /// can be played without any of them.
    fn more(self, why: Error, losses: &mut Losses) -> Result<Self> {
        let (next, lost) = match self {
            Self::Nothing => (Self::Spare, "the scripts nothing in the mission runs are left out"),
            Self::Spare => (Self::Vignettes, "no vignette plays"),
            Self::Vignettes => (Self::Films, "no film plays"),
            Self::Films => return Err(why),
        };
        losses.add(format!("scripts: {lost}: {why}"));
        Ok(next)
    }
}

/// The scripts that nothing runs: no script that does calls them, and no
/// objective asks for them.
fn spare(program: &Program, objectives: &Objectives) -> BTreeSet<usize> {
    let tasks = objectives.all.iter().flat_map(|o| &o.tasks);
    let asked = tasks.flat_map(|t| [t.condition, t.entry, t.command, t.exhaustion]).flatten();
    let run = campaign::played::run(program, asked);
    (0..program.scripts.len()).filter(|i| !run.contains(i)).collect()
}
