//! What the Skybox screen sets of one layer by its numbers and by a corner
//! (docs/apps/studio/design/skybox.md, "What is picked"), what the built sky
//! does not do of it, and a sky of the game's, or some of it, taken for the
//! level or put among the maker's own ("Opening one of the game's").

use std::collections::BTreeMap;
use std::path::PathBuf;

use sky_edit::{Kind, Sky};
use skybox::take;

pub use skybox::Bring;

use super::App;
use super::kept::Kept;
use super::sky_scene::{said, why_out};

/// The maker's own skies, under the data root: they are for any level.
const MINE: &str = "my-skies.json";
/// The longest name one has.
const LONGEST: usize = 64;

type Skies = BTreeMap<String, Sky>;

/// The maker's own skies, and which data root they were read from.
#[derive(Default)]
pub struct Mine(Option<(PathBuf, Kept<Skies>)>);

/// Where a sky that is taken goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TakeTo {
    /// The level's, in place of the one it has.
    InPlace,
    /// Over all that is in the level's sky.
    OnTop,
    /// Among the maker's own under a name. Nothing changes on the level.
    MySkies(String),
}

impl App {
    /// The number of a new drag, for [`App::sky_put_at`] and
    /// [`App::sky_size_to`]: all that is done under one is one step of Undo.
    pub fn sky_new_drag(&mut self) -> u64 {
        self.sky_list.drags += 1;
        self.sky_list.drags
    }

    /// That the level's sky has a layer `id`, or why not.
    pub fn sky_has(&self, id: &str) -> Result<(), String> {
        let there = self.own_sky()?.layer(id).is_some();
        there.then_some(()).ok_or_else(|| format!("the sky has no layer called {id:?}"))
    }

    /// Where the layer `id` is seen at `hour`: degrees across from north by
    /// way of west, degrees up, and units away, 0 when it is painted. `None`
    /// for one that is all round.
    pub fn sky_seen_at(&self, id: &str, hour: f32) -> Option<[f32; 3]> {
        self.level_sky()?.seen_at(id, hour)
    }

    /// Stands the layer `id` there at the hour that is shown. How far away is
    /// nothing to what is painted.
    pub fn sky_put_at(&mut self, id: &str, to: [f32; 3], drag: u64) -> Result<(), String> {
        let op = self.own_sky()?.put_at(id, to, self.sky_hour()).map_err(|e| e.to_string())?;
        self.level_sky_drag(&[op], drag)
    }

    /// How wide and how tall the layer `id` is seen at the hour that is
    /// shown: units for a piece, degrees for a body and for hills. `None` for
    /// what has no such size, and for a piece that is not there.
    pub fn sky_size(&mut self, id: &str) -> Option<[f32; 2]> {
        let hour = self.sky_hour();
        let of = |n: &sky_edit::Number| sky_edit::day::at(n, hour);
        match &self.level_sky()?.layer(id)?.kind {
            Kind::Moon(orb) | Kind::Planet(orb) => Some([of(&orb.size); 2]),
            Kind::Far(far) => Some([far.wide, of(&far.high)]),
            Kind::Piece(_) => {
                let (sky, loaded) = self.sky_and_files().ok()?;
                self.need_skies().ok()?.seen_size(&sky, &loaded.files, id, hour).ok()
            }
            Kind::Stars(_) | Kind::Ring(_) | Kind::Clouds(_) => None,
        }
    }

    /// Makes the layer `id` so many times as wide and as tall as it was when
    /// the drag began. The same twice keeps its shape.
    pub fn sky_size_to(&mut self, id: &str, times: [f32; 2], drag: u64) -> Result<(), String> {
        self.sky_has(id)?;
        let mut sky = self.own_sky()?;
        let at = sky.layers.iter().position(|l| l.id == id).expect("it was looked for");
        match &self.sky_list.sizing {
            Some((number, was)) if *number == drag && was.id == id => sky.layers[at] = (**was).clone(),
            _ => self.sky_list.sizing = Some((drag, Box::new(sky.layers[at].clone()))),
        }
        let op = sky.sized(id, times, self.sky_hour()).map_err(|e| e.to_string())?;
        self.level_sky_drag(&[op], drag)
    }

    /// Has the piece `id` turn to the eye wherever it is put, or no longer. A
    /// flat one is turned to look straight at it. One step of Undo.
    pub fn sky_face(&mut self, id: &str, on: bool) -> Result<(), String> {
        let (sky, loaded) = self.sky_and_files()?;
        let hour = self.sky_hour();
        let op = self.need_skies()?.faced(&sky, &loaded.files, id, on, hour)?;
        // Not a step of the layer's numbers, which would join the next one.
        let drag = self.sky_new_drag();
        self.level_sky_drag(&[op], drag)
    }

    /// What the built sky does not do of the layer `id`, a line each; none
    /// when a game draws it as the document has it.
    pub fn sky_in_game(&self, id: &str) -> Vec<String> {
        let Some(sky) = self.level_sky() else { return Vec::new() };
        let mut out = Vec::new();
        for note in self.level_sky_notes() {
            if let Some(why) = why_out(note, id) {
                out.push(format!("A build leaves it out: {why}"));
            } else if let Some(why) = said(note, id) {
                out.push(sentence(why));
            }
        }
        let baked = !self.pairing.environment.own.sky_tags().is_empty();
        out.extend(skybox::game::not_done(sky, id, baked));
        out
    }

    /// Takes the sky `path` of `map`, or what `bring` says of it, one step of
    /// Undo; the level's own with neither named. Answers what of it did not
    /// come across.
    pub fn sky_take_part(
        &mut self,
        map: Option<&str>,
        path: Option<&str>,
        bring: &Bring,
        to: TakeTo,
    ) -> Result<Vec<String>, String> {
        let opened = self.sky_open(map, path)?;
        let mut notes = opened.notes.clone();
        if bring.fog && opened.fog.is_none() {
            notes.push("that sky has no fog of its own".to_owned());
        }
        match to {
            TakeTo::InPlace => {
                let sky = take::in_place(&opened, bring, self.level_sky()).map_err(|e| e.to_string())?;
                self.level_sky_wear(sky)?;
            }
            TakeTo::OnTop => {
                let sky = self.own_sky()?;
                let (ops, more) = take::on_top(&opened, bring, &sky).map_err(|e| e.to_string())?;
                notes.extend(more);
                self.level_sky_edit_all(&ops)?;
            }
            TakeTo::MySkies(name) => {
                let sky = take::in_place(&opened, bring, None).map_err(|e| e.to_string())?;
                self.keep_mine(&name, sky)?;
            }
        }
        Ok(notes)
    }

    fn mine(&mut self) -> &mut Kept<Skies> {
        let root = self.data_root();
        let mine = &mut self.my_skies.0;
        if mine.as_ref().is_some_and(|(read, _)| *read != root) {
            *mine = None;
        }
        let read = || {
            let kept = Kept::at(&root, MINE);
            (root.clone(), kept)
        };
        &mut mine.get_or_insert_with(read).1
    }

    /// The maker's own skies by name, for any level to take.
    pub fn sky_mine(&mut self) -> Vec<(String, Sky)> {
        self.mine().now().iter().map(|(name, sky)| (name.clone(), sky.clone())).collect()
    }

    /// Reads them again: another window may have put one there.
    pub fn sky_mine_again(&mut self) {
        self.my_skies.0 = None;
    }

    fn keep_mine(&mut self, name: &str, sky: Sky) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > LONGEST || name.chars().any(char::is_control) {
            return Err(format!("A sky is called something of 1 to {LONGEST} letters"));
        }
        let put = |all: &mut Skies| {
            let free = !all.contains_key(name);
            if free {
                all.insert(name.to_owned(), sky);
            }
            free
        };
        match self.mine().change(put) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("My skies has a {name:?} already")),
            Err(e) => Err(format!("My skies: {e}")),
        }
    }

    /// Puts the level's sky among the maker's own as `name`. Answers the
    /// files it names, which another level's package has to be given.
    pub fn sky_keep_mine(&mut self, name: &str) -> Result<Vec<String>, String> {
        let sky = self.own_sky()?;
        let named = files(&sky);
        self.keep_mine(name, sky)?;
        Ok(named)
    }

    /// Takes the sky `name` out of the maker's own.
    pub fn sky_drop_mine(&mut self, name: &str) -> Result<(), String> {
        match self.mine().change(|all| all.remove(name)) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(format!("My skies has no {name:?}")),
            Err(e) => Err(format!("My skies: {e}")),
        }
    }

    /// Gives the level the sky `name` of the maker's own, one step of Undo.
    pub fn sky_wear_mine(&mut self, name: &str) -> Result<(), String> {
        let sky = self.mine().now().get(name).cloned();
        self.level_sky_wear(sky.ok_or_else(|| format!("My skies has no {name:?}"))?)
    }
}

/// The files of the maker's own that `sky` names, with their endings.
pub fn files(sky: &Sky) -> Vec<String> {
    skybox::files::named(sky).into_iter().map(|(file, ending)| format!("{file}.{ending}")).collect()
}

/// `why` as a sentence of its own.
fn sentence(why: &str) -> String {
    let mut letters = why.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}
