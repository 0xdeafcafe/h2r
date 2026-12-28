//! Taking a take out of the sound it was added to, and what that leaves: the
//! takes after it are called one less, in their files, in the documents they
//! were made with and in the tabs that are open.
//!
//! ```text
//! rain-1.wav, rain-1.mix.yaml    taken out: the sound goes, its document is kept
//! rain-2.wav, rain-2.mix.yaml    is rain-1 from then on
//! out-rain-1.mix.yaml            the document that is kept, which goes nowhere
//! ```
//!
//! A part of a looping sound is taken out the same way (`loop_save`), and its
//! documents with it.
//!
//! It is one step of the sound it was asked of ([`Out`]). Undo reverts what
//! the package's journal has of it, which puts the files back as they were to
//! the byte, and gives the open tabs their numbers again. Redo reverts that.
//! Either is refused when one of the files was written since.
use std::path::PathBuf;
use std::sync::Arc;

use map::TagId;
use sound_edit::{Looping, Project, Target, Wave};

use super::super::audition::sound_named;
use super::super::package_doc::{self, Moved};
use super::super::sound_replace::{package_dir_in, take_file};
use super::super::App;
use super::Mix;
use super::files::MIX;
use super::loop_save::Has;

/// A sound that a take is taken out of.
struct Of {
    has: Has,
    path: String,
    /// Where the files of a replacement of one of the level's are.
    stem: Option<String>,
}

/// What is taken out of a sound.
#[derive(Clone, Debug)]
pub(super) enum What {
    /// The take that `of` says, of the sounds at `paths` and of the parts of
    /// a looping sound that `of` says.
    Take { of: Target, paths: Vec<String> },
    /// What `into` says of looping sound `tag`: a track with all of its, an
    /// alternate with the way out of it, or one sound.
    Part { tag: String, into: Looping },
}

impl What {
    /// Whether the take that `goes` says is of the same sound.
    fn same(of: &Target, paths: &[String], goes: &Target) -> bool {
        goes.range == of.range
            && match goes.looping {
                None => paths.iter().any(|path| path.eq_ignore_ascii_case(&goes.tag)),
                looping => looping == of.looping && goes.tag.eq_ignore_ascii_case(&of.tag),
            }
    }

    /// Whether `into` is a track, and one is called less after it.
    fn track(into: Looping) -> bool {
        into.goes_round() && !into.alternate
    }
}

/// Something that was taken out of a sound: what that is to a document.
#[derive(Clone, Debug)]
pub(super) struct Gone {
    /// Which taking out it was, of all of them.
    serial: u64,
    what: What,
}

impl Gone {
    /// `project` goes nowhere when it went there, and to one less when it
    /// went after it.
    fn out(&self, project: &mut Project) {
        let Some(goes) = &mut project.target else { return };
        let gone = match &self.what {
            What::Take { of, paths } => {
                if !What::same(of, paths, goes) || goes.permutation < of.permutation {
                    return;
                }
                if goes.permutation > of.permutation {
                    goes.permutation -= 1;
                    return;
                }
                true
            }
            What::Part { tag, into } => {
                let Some(l) = goes.looping.as_mut().filter(|_| goes.tag.eq_ignore_ascii_case(tag)) else { return };
                let of_track = l.detail.is_none() && l.track == into.track;
                if What::track(*into) {
                    if l.detail.is_none() && l.track > into.track {
                        l.track -= 1;
                        return;
                    }
                    of_track
                } else if into.goes_round() {
                    of_track && l.alternate
                } else {
                    *l == *into
                }
            }
        };
        if gone {
            project.taken = project.target.take().map(|target| (self.serial, target));
        }
    }

    /// [`Self::out`] taken back.
    fn back(&self, project: &mut Project) {
        let Some(goes) = &mut project.target else {
            if project.taken.as_ref().is_some_and(|(serial, _)| *serial == self.serial) {
                project.target = project.taken.take().map(|(_, target)| target);
            }
            return;
        };
        match &self.what {
            What::Take { of, paths } => {
                if What::same(of, paths, goes) && goes.permutation >= of.permutation {
                    goes.permutation += 1;
                }
            }
            What::Part { tag, into } => {
                if What::track(*into)
                    && goes.tag.eq_ignore_ascii_case(tag)
                    && let Some(l) = goes.looping.as_mut().filter(|l| l.detail.is_none() && l.track >= into.track)
                {
                    l.track += 1;
                }
            }
        }
    }
}

/// A sound of the level that a take was taken out of, as it is heard here.
pub(super) struct Heard {
    key: (String, TagId),
    range: usize,
    at: usize,
    /// The takes from `at` on that were made here, before.
    were: Vec<(usize, Arc<Wave>)>,
}

/// What taking something out did to the documents of the package, from and to
/// where each was moved, and to the sounds of the level.
pub(super) type Did = (Vec<(PathBuf, PathBuf)>, Vec<Heard>);

/// Something that was taken out of a sound, as the step it is of the sound it
/// was asked of.
pub(super) struct Out {
    name: String,
    /// The same with the sound's name, for the package's journal.
    of: String,
    gone: Gone,
    package: String,
    /// The changes of the journal that the step's other side takes back.
    changes: Vec<String>,
    moved: Vec<(PathBuf, PathBuf)>,
    sounds: Vec<Heard>,
    /// The open sounds that were given other numbers.
    tabs: Vec<u64>,
}

/// The name, beside `stem`, that a document which goes nowhere is kept by.
fn aside(files: &[String], stem: &str) -> String {
    let (folder, name) = stem.rsplit_once('/').map_or(("", stem), |(folder, name)| (folder, name));
    let named = |n: usize| {
        let name = if n < 2 { format!("out-{name}") } else { format!("out{n}-{name}") };
        if folder.is_empty() { name } else { format!("{folder}/{name}") }
    };
    let free = |stem: &String| !files.contains(&format!("{stem}{MIX}"));
    (1..).map(named).find(free).unwrap_or_else(|| named(1))
}

impl Mix {
    /// Something is out of a sound, or `back` in it, and what this goes into
    /// may be called something else for it, now and at every step. The one it
    /// was `asked` of has a step that says so.
    fn renumber(&mut self, gone: &Gone, back: bool, asked: bool) {
        let was = self.project().target.clone();
        let now = |project: &mut Project| if back { gone.back(project) } else { gone.out(project) };
        now(&mut self.saved);
        if !asked {
            self.history.each(now);
        }
        self.takes = None;
        if self.project().target != was {
            self.run = None;
            let _ = self.settle();
        }
    }

    /// Which of [`Mix::outs`] the next step of Undo, or of Redo, is.
    fn next_out(&self, undo: bool) -> Option<usize> {
        let next = self.history.ahead(undo)?;
        let (without, with) = if undo { (next, self.project()) } else { (self.project(), next) };
        let of = |project: &Project| project.taken.as_ref().map(|(serial, _)| *serial);
        let serial = of(with).filter(|serial| of(without) != Some(*serial))?;
        self.outs.iter().position(|out| out.gone.serial == serial)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Makes `moves` in `package`, and has every saved document of it go
    /// where `gone` leaves it. It is then called what `place` says of where
    /// it goes and what it was called, less its ending; one that goes nowhere
    /// is kept beside. The documents that moved, from and to.
    pub(super) fn mix_moved(
        &mut self,
        package: &str,
        mut moves: Vec<Moved>,
        gone: &Gone,
        place: &dyn Fn(&Target, &str) -> String,
    ) -> Result<Vec<(PathBuf, PathBuf)>, String> {
        let data = self.data_root();
        let dir = package_dir_in(&data, package)?;
        let manifest = package_doc::manifest_of(&data, package).map_err(|e| e.to_string())?;
        let files: Vec<String> = manifest.items.into_iter().filter_map(|i| i.source).collect();
        let mut paths = Vec::new();
        for (file, stem) in files.iter().filter_map(|f| Some((f, f.strip_suffix(MIX)?))) {
            let path = dir.join(file);
            let said = |e: String| format!("{}: {e}", path.display());
            let text = hostfs::read_to_string(&path).map_err(|e| said(e.to_string()))?;
            let mut project = Project::from_yaml(&text).map_err(said)?;
            let was = project.target.clone();
            gone.out(&mut project);
            if project.target == was {
                continue;
            }
            let to = match &project.target {
                Some(target) => place(target, stem),
                None => aside(&files, stem),
            };
            let name = format!("{to}{MIX}");
            moves.push(Moved { from: file.clone(), to: Some(name.clone()), bytes: Some(project.to_yaml().into_bytes()) });
            if to != stem {
                // The sounds it plays go with it.
                let parts = files.iter().filter_map(|f| Some((f, f.strip_prefix(stem)?.strip_prefix(".mix/")?)));
                moves.extend(parts.map(|(from, part)| Moved { from: from.clone(), to: Some(format!("{to}.mix/{part}")), bytes: None }));
            }
            paths.push((path, dir.join(name)));
        }
        package_doc::move_files(&data, package, &moves).map_err(|e| e.to_string())?;
        Ok(paths)
    }

    /// Takes `what` out of a sound, in `package`, as one step of sound `id`
    /// that is called `name`. `make` does it to the package, which is as it
    /// was when that is refused.
    pub(super) fn mix_out(
        &mut self,
        id: u64,
        package: String,
        name: String,
        what: What,
        make: impl FnOnce(&mut Self, &Gone) -> Result<Did, String>,
    ) -> Result<(), String> {
        let tag = match &what {
            What::Take { of, .. } => &of.tag,
            What::Part { tag, .. } => tag,
        };
        let of = format!("{name} of {}", tag.rsplit('\\').next().unwrap_or(tag));
        self.mixes.outs += 1;
        let gone = Gone { serial: self.mixes.outs, what };
        let had = self.change_list(&package)?.len();
        let made = make(self, &gone);
        let mut changes: Vec<String> = self.change_list(&package)?.into_iter().skip(had).map(|change| change.id).collect();
        let (moved, sounds) = match made {
            Ok(did) => did,
            Err(why) => {
                self.changes_revert(&package, &mut changes, &format!("{of}, not done")).map_err(|e| format!("{why}. Could not put {package} back: {e}"))?;
                return Err(why);
            }
        };
        for change in &changes {
            if let Err(why) = self.change_rename(&package, change, &of) {
                self.error(why);
            }
        }
        let mut out = Out { name, of, gone, package, changes, moved, sounds, tabs: Vec::new() };
        self.mix_renumber(id, &mut out, false);
        let mix = self.mixes.get_mut(id)?;
        mix.step(&out.name, None, |project| {
            out.gone.out(project);
            Ok(())
        })?;
        mix.outs.push(out);
        Ok(())
    }

    /// The open sounds follow what the package has: `out` is done, or taken
    /// `back`. Sound `id` is the one it was asked of.
    fn mix_renumber(&mut self, id: u64, out: &mut Out, back: bool) {
        let mut tabs: Vec<u64> = self.mixes.all().iter().filter(|m| self.patch_package(m.package.as_deref()) == out.package).map(|m| m.id).collect();
        if back {
            tabs.append(&mut out.tabs);
        }
        for mix in &mut self.mixes.open {
            let was = |(from, to): &(PathBuf, PathBuf)| if back { (to.clone(), from.clone()) } else { (from.clone(), to.clone()) };
            if let Some((_, to)) = out.moved.iter().map(was).find(|(from, _)| Some(from) == mix.path.as_ref()) {
                mix.path = Some(to);
            }
            if mix.id == id || tabs.contains(&mix.id) {
                mix.renumber(&out.gone, back, mix.id == id);
            }
        }
        out.tabs = tabs;
        self.packages_changed();
        #[cfg(feature = "native")]
        self.play_sound_saved(&out.package);
    }

    /// The last step of sound `id` undone, or made again: its name. One that
    /// took something out of a sound puts the package back too, and the other
    /// sounds that are open. It is refused, and nothing changes, when that
    /// can't be done.
    pub fn mix_undo_redo(&mut self, id: u64, undo: bool) -> Result<Option<String>, String> {
        let mix = self.mixes.get_mut(id)?;
        if let Some(at) = mix.next_out(undo) {
            let mut out = mix.outs.remove(at);
            let done = self.mix_out_step(id, &mut out, undo);
            self.mixes.get_mut(id)?.outs.push(out);
            done?;
        }
        let name = self.mixes.get_mut(id)?.undo_redo(undo);
        self.mix_follow(id);
        Ok(name)
    }

    /// `out`, a step of sound `id`, undone in the package and in every other
    /// sound that is open, or made again.
    fn mix_out_step(&mut self, id: u64, out: &mut Out, undo: bool) -> Result<(), String> {
        let (called, verb) = if undo { (format!("{}, undone", out.of), "undone") } else { (out.of.clone(), "done again") };
        self.changes_revert(&out.package, &mut out.changes, &called).map_err(|why| format!("{} can't be {verb}: {why}", out.name))?;
        self.mix_renumber(id, out, undo);
        for sound in &out.sounds {
            if undo {
                self.replaced_back(&sound.key, sound.range, sound.at, &sound.were);
            } else {
                self.replaced_out(&sound.key, sound.range, sound.at);
            }
            self.mouths_changed(&sound.key);
        }
        Ok(())
    }

    /// Takes the take that sound `id` goes into out of its sound, which a
    /// package added it to, and out of every part of a looping sound that has
    /// as many. `id` stays open and goes nowhere. It is one step of `id`.
    pub fn mix_take_out(&mut self, id: u64) -> Result<(), String> {
        let mix = self.mixes.get(id)?;
        let named = mix.package.clone();
        let target = mix.project().target.clone().ok_or("it goes into no sound")?;
        let takes = self.mix_takes(id);
        let (range, at) = (target.range, target.permutation);
        if at >= takes.count {
            return Err("the take it goes into is not saved yet".into());
        }
        if at < takes.own {
            return Err(format!("take {} is the sound's own, and only one that was added to it is taken out: save over it to change it", at + 1));
        }
        let package = self.save_package(named.as_deref())?;
        let sounds = match (target.looping, sound_named(self.shown_tags(), &target.tag)) {
            (Some(_), _) => self.loop_sounds(&package, &target)?,
            (None, Some(tag)) => vec![Has::Level(tag)],
            (None, None) => vec![Has::Own(target.tag.clone())],
        };
        let mut of = Vec::new();
        for has in sounds {
            let path = match &has {
                Has::None => continue,
                Has::Level(tag) => self.shown_tags().tag(*tag).map(|t| t.name.clone()).unwrap_or_default(),
                Has::Own(path) => path.clone(),
            };
            of.push(Of { has, path, stem: None });
        }
        let what = What::Take { of: target, paths: of.iter().map(|o| o.path.clone()).collect() };
        self.mix_out(id, package.clone(), format!("Take out take {}", at + 1), what, |app, gone| {
            let mut moves = Vec::new();
            for o in &mut of {
                let made = match &o.has {
                    Has::None => continue,
                    Has::Level(tag) => {
                        let (stem, made) = app.sound_take_out(*tag, range, at, &package)?;
                        o.stem = Some(stem);
                        made
                    }
                    Has::Own(path) => app.new_take_out(&package, path, at)?,
                };
                moves.extend(made);
                moves.extend(app.mouths_without(&package, &o.path, range, at)?);
            }
            let place = |goes: &Target, was: &str| {
                if goes.looping.is_some() {
                    return Self::loop_stem(goes);
                }
                let stem = of.iter().find(|o| o.path.eq_ignore_ascii_case(&goes.tag)).and_then(|o| o.stem.as_ref());
                // One of the package's own keeps the file it has.
                let Some(stem) = stem else { return was.to_owned() };
                take_file(stem, goes.range, goes.permutation).trim_end_matches(".wav").to_owned()
            };
            let moved = app.mix_moved(&package, moves, gone, &place)?;
            let mut sounds = Vec::new();
            for o in &of {
                if let Has::Level(tag) = o.has {
                    let key = app.sound_key(tag);
                    let were = app.replaced_out(&key, range, at);
                    sounds.push(Heard { key, range, at, were });
                }
            }
            Ok((moved, sounds))
        })
    }
}
