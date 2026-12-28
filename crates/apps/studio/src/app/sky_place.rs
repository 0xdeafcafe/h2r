//! What the Skybox screen sets of one layer by its numbers and by a corner
//! (docs/apps/studio/design/skybox.md, "What is picked"), what the built sky
//! does not do of it, and a sky of the game's, or some of it, taken for the
//! level or put among the maker's own ("Opening one of the game's").

use sky_edit::{Kind, Sky};
use skybox::{Opened, take};

pub use skybox::Bring;

use super::App;
use super::sky_scene::{said, why_out};

mod mine;
pub use mine::Mine;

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
                // One that is not cut yet has its level read first.
                if self.reads_kept_aside() && !self.sky_seen().ok()?.scene.pieces.iter().any(|p| p.id == id) {
                    return None;
                }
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
        self.sky_take_opened(&opened, bring, to)
    }

    /// The same of a sky that is open.
    pub fn sky_take_opened(&mut self, opened: &Opened, bring: &Bring, to: TakeTo) -> Result<Vec<String>, String> {
        let mut notes = opened.notes.clone();
        if bring.fog && opened.fog.is_none() {
            notes.push("that sky has no fog of its own".to_owned());
        }
        match to {
            TakeTo::InPlace => {
                let sky = take::in_place(opened, bring, self.level_sky()).map_err(|e| e.to_string())?;
                self.level_sky_wear(sky)?;
            }
            TakeTo::OnTop => {
                let sky = self.own_sky()?;
                let (ops, more) = take::on_top(opened, bring, &sky).map_err(|e| e.to_string())?;
                notes.extend(more);
                self.level_sky_edit_all(&ops)?;
            }
            TakeTo::MySkies(name) => {
                let sky = take::in_place(opened, bring, None).map_err(|e| e.to_string())?;
                self.keep_mine(&name, sky)?;
            }
        }
        Ok(notes)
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
